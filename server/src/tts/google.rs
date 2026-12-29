//! Google Cloud Text-to-Speech (Chirp 3 HD). It answers only once the whole sound is made, so
//! the first sentence is asked for on its own, at the same time as the rest.

use std::sync::Mutex;
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use super::{language, warm_due};

pub const FEMALE: [&str; 14] = [
    "Achernar", "Aoede", "Autonoe", "Callirrhoe", "Despina", "Erinome", "Gacrux", "Kore",
    "Laomedeia", "Leda", "Pulcherrima", "Sulafat", "Vindemiatrix", "Zephyr",
];
pub const MALE: [&str; 16] = [
    "Achird", "Algenib", "Algieba", "Alnilam", "Charon", "Enceladus", "Fenrir", "Iapetus", "Orus",
    "Puck", "Rasalgethi", "Sadachbia", "Sadaltager", "Schedar", "Umbriel", "Zubenelgenubi",
];

const DEFAULT_REGION: &str = "asia-northeast1";
const SAMPLE_RATE: u32 = 24000;
/// The service's limit on the text of one request.
const MAX_BYTES: usize = 5000;
/// A first sentence shorter than this takes the next one with it.
const SHORT_CHARS: usize = 12;
const AT_A_TIME: usize = 4;

pub struct Google {
    key: String,
    /// Replaced only by tests.
    pub base: String,
    pub(super) warmed_at: Mutex<Option<Instant>>,
}

impl Google {
    /// `None` without a key. A bad region is an error either way.
    pub fn from_values(key: Option<String>, region: Option<String>) -> Result<Option<Google>, String> {
        let region = region.unwrap_or_else(|| DEFAULT_REGION.to_string());
        let valid = !region.is_empty()
            && region.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return Err(format!(
                "POPSEARCH_GOOGLE_TTS_REGION must be lowercase letters, digits and hyphens, got {region:?}."
            ));
        }
        let base = if region == "global" {
            "https://texttospeech.googleapis.com".to_string()
        } else {
            format!("https://{region}-texttospeech.googleapis.com")
        };
        Ok(key.map(|key| Google { key, base, warmed_at: Mutex::new(None) }))
    }

    fn request(&self, http: &reqwest::Client, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        http.request(method, format!("{}{path}", self.base))
            .header("x-goog-api-key", &self.key)
            .header("User-Agent", "popsearch")
    }

    fn synthesis(
        &self,
        http: &reqwest::Client,
        text: &str,
        locale: &str,
        name: &str,
        rate: f64,
    ) -> reqwest::RequestBuilder {
        let body = json!({
            "input": { "text": text },
            "voice": { "languageCode": locale, "name": format!("{locale}-Chirp3-HD-{name}") },
            "audioConfig": {
                "audioEncoding": "LINEAR16",
                "sampleRateHertz": SAMPLE_RATE,
                "speakingRate": rate,
            },
        });
        self.request(http, reqwest::Method::POST, "/v1/text:synthesize")
            .header("Content-Type", "application/json")
            .body(body.to_string())
    }

    /// Cheap authenticated requests that leave connections in the pool: two, since the client
    /// speaks HTTP/1.1 and a reading asks for two parts at once.
    pub(super) fn warm(&self, http: &reqwest::Client, now: Instant) {
        if !warm_due(&self.warmed_at, now) {
            return;
        }
        for _ in 0..2 {
            let request = self.request(http, reqwest::Method::GET, "/v1/voices?languageCode=ko-KR");
            tokio::spawn(async move {
                let Ok(mut response) = request.send().await else {
                    return;
                };
                // Read to the end so that the connection returns to the pool.
                while let Ok(Some(_)) = response.chunk().await {}
            });
        }
    }

    /// The sound of `text` as PCM, part by part in order. 502 when the first part fails.
    pub(super) async fn speak(
        &self,
        http: &reqwest::Client,
        text: &str,
        name: &str,
        rate: f64,
    ) -> Response {
        let locale = language(text);
        let requests: Vec<_> = parts(text)
            .iter()
            .map(|part| self.synthesis(http, part, locale, name, rate))
            .collect();
        let (sender, mut receiver) = mpsc::unbounded_channel();
        // A task of its own, so that the later parts go on while the first is being sent.
        let task = AbortOnDrop(tokio::spawn(async move {
            let mut answers = futures_util::stream::iter(requests.into_iter().map(fetch))
                .buffered(AT_A_TIME);
            while let Some(part) = answers.next().await {
                let failed = part.is_err();
                if sender.send(part).is_err() || failed {
                    break;
                }
            }
        }));
        let Some(Ok(first)) = receiver.recv().await else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        // `task` goes with the body: when the page goes away, all requests stop.
        let rest = futures_util::stream::unfold((receiver, task), |(mut receiver, task)| async move {
            let part = receiver
                .recv()
                .await?
                .map_err(|()| std::io::Error::other("speech service failed"));
            Some((part, (receiver, task)))
        });
        let body = futures_util::stream::once(std::future::ready(Ok::<_, std::io::Error>(first)))
            .chain(rest);
        (
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Body::from_stream(body),
        )
            .into_response()
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "audioContent")]
    audio: String,
}

/// One part's PCM. Only the status is logged.
async fn fetch(request: reqwest::RequestBuilder) -> Result<Bytes, ()> {
    let response = match request.send().await {
        Ok(response) if response.status() == reqwest::StatusCode::OK => response,
        Ok(response) => {
            eprintln!("popsearch-server: speech service status {}", response.status().as_u16());
            return Err(());
        }
        Err(_) => {
            eprintln!("popsearch-server: cannot reach the speech service");
            return Err(());
        }
    };
    let body = response.bytes().await.map_err(|_| {
        eprintln!("popsearch-server: the speech service answer broke off");
    })?;
    serde_json::from_slice::<Answer>(&body)
        .ok()
        .and_then(|a| base64::engine::general_purpose::STANDARD.decode(a.audio).ok())
        .and_then(|wav| pcm(&wav).map(Bytes::copy_from_slice))
        .ok_or_else(|| eprintln!("popsearch-server: unreadable speech service answer"))
}

/// The samples of a 16-bit mono 24000 Hz PCM WAV file, or `None` for anything else. A `data`
/// chunk that claims more than there is (a header written before the length was known) gives
/// the whole samples that are there.
fn pcm(wav: &[u8]) -> Option<&[u8]> {
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut chunks = wav.get(12..)?;
    let mut format_ok = false;
    loop {
        let id = chunks.get(..4)?;
        let size = u32::from_le_bytes(chunks.get(4..8)?.try_into().ok()?) as usize;
        let after = chunks.get(8..)?;
        if id == b"data" {
            let samples = match after.get(..size) {
                Some(content) => (size % 2 == 0).then_some(content)?,
                None => &after[..after.len() - after.len() % 2],
            };
            return (format_ok && !samples.is_empty()).then_some(samples);
        }
        let content = after.get(..size)?;
        if id == b"fmt " {
            let u16_at = |at: usize| Some(u16::from_le_bytes(content.get(at..at + 2)?.try_into().ok()?));
            let rate = u32::from_le_bytes(content.get(4..8)?.try_into().ok()?);
            // PCM, mono, 24000 Hz, 16 bits.
            if u16_at(0)? != 1 || u16_at(2)? != 1 || rate != SAMPLE_RATE || u16_at(14)? != 16 {
                return None;
            }
            format_ok = true;
        }
        // Chunks are padded to an even length.
        chunks = chunks.get(8 + size + size % 2..)?;
    }
}

/// As `sentences()` in `src/speak.ts`.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = c == '\n'
            || matches!(c, '.' | '!' | '?' | '。' | '…')
                && chars.peek().is_some_and(|&(_, next)| next.is_whitespace());
        if ends {
            out.push(&text[start..at + c.len_utf8()]);
            start = at + c.len_utf8();
        }
    }
    out.push(&text[start..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).collect()
}

/// The sentences joined into as few texts of at most `MAX_BYTES` as they fit in, in order.
fn pack(sentences: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for &sentence in sentences {
        let mut rest = sentence;
        // A sentence over the limit is cut at a space where there is one.
        while rest.len() > MAX_BYTES {
            let mut end = MAX_BYTES;
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let end = rest[..end].rfind(char::is_whitespace).filter(|&at| at > 0).unwrap_or(end);
            out.push(rest[..end].trim_end().to_string());
            rest = rest[end..].trim_start();
        }
        match out.last_mut() {
            Some(last) if last.len() + 1 + rest.len() <= MAX_BYTES => {
                last.push('\n');
                last.push_str(rest);
            }
            _ => out.push(rest.to_string()),
        }
    }
    out
}

/// The texts of the requests: the first sentence, then the rest.
fn parts(text: &str) -> Vec<String> {
    let sentences = sentences(text);
    let short = sentences.first().is_some_and(|s| s.chars().count() < SHORT_CHARS);
    let (first, rest) = sentences.split_at(sentences.len().min(if short { 2 } else { 1 }));
    let mut out = pack(first);
    out.extend(pack(rest));
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn wav(samples: &[u8], channels: u16, rate: u32, bits: u16, extra: bool) -> Vec<u8> {
        let mut chunks = Vec::new();
        let mut chunk = |id: &[u8], content: &[u8]| {
            chunks.extend_from_slice(id);
            chunks.extend_from_slice(&(content.len() as u32).to_le_bytes());
            chunks.extend_from_slice(content);
            if content.len() % 2 == 1 {
                chunks.push(0);
            }
        };
        let mut format = Vec::new();
        format.extend_from_slice(&1u16.to_le_bytes());
        format.extend_from_slice(&channels.to_le_bytes());
        format.extend_from_slice(&rate.to_le_bytes());
        format.extend_from_slice(&(rate * 2).to_le_bytes());
        format.extend_from_slice(&2u16.to_le_bytes());
        format.extend_from_slice(&bits.to_le_bytes());
        chunk(b"fmt ", &format);
        if extra {
            chunk(b"LIST", b"odd");
        }
        chunk(b"data", samples);
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(chunks.len() as u32 + 4).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(&chunks);
        out
    }

    #[test]
    fn config() {
        assert!(Google::from_values(None, None).unwrap().is_none());
        for (region, base) in [
            (None, "https://asia-northeast1-texttospeech.googleapis.com"),
            (Some("us-central1"), "https://us-central1-texttospeech.googleapis.com"),
            (Some("global"), "https://texttospeech.googleapis.com"),
        ] {
            let google = Google::from_values(Some("k".into()), region.map(String::from)).unwrap().unwrap();
            assert_eq!(google.base, base);
        }
        for bad in ["Tokyo", "a.b", "x/y", "a b", ""] {
            assert!(Google::from_values(None, Some(bad.into())).is_err(), "{bad}");
        }
    }

    #[test]
    fn wav_walking() {
        for extra in [false, true] {
            assert_eq!(pcm(&wav(b"abcd", 1, 24000, 16, extra)), Some(&b"abcd"[..]));
        }
        assert_eq!(pcm(&wav(b"abcd", 2, 24000, 16, false)), None);
        assert_eq!(pcm(&wav(b"abcd", 1, 22050, 16, false)), None);
        assert_eq!(pcm(&wav(b"abcd", 1, 24000, 8, false)), None);
        assert_eq!(pcm(&wav(b"abc", 1, 24000, 16, false)), None);
        let whole = wav(b"abcd", 1, 24000, 16, false);
        // `data` claims more than there is: the whole samples that are there.
        assert_eq!(pcm(&whole[..whole.len() - 1]), Some(&b"ab"[..]));
        let mut unknown = whole.clone();
        let size_at = whole.len() - 8;
        unknown[size_at..size_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(pcm(&unknown), Some(&b"abcd"[..]));
        // No samples at all.
        assert_eq!(pcm(&whole[..whole.len() - 3]), None);
        assert_eq!(pcm(&whole[..whole.len() - 4]), None);
        assert_eq!(pcm(&wav(b"", 1, 24000, 16, false)), None);
        // Other chunks stay strict: a `fmt ` that claims more than there is.
        let mut long_format = whole.clone();
        long_format[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(pcm(&long_format), None);
        assert_eq!(pcm(b"abcd"), None);
        assert_eq!(pcm(b""), None);
    }

    #[test]
    fn splitting() {
        assert_eq!(sentences("가. 나!  다?\n라… 3.5 마"), ["가.", "나!", "다?", "라…", "3.5 마"]);
        assert_eq!(parts("첫 문장은 이만큼 깁니다. 둘째. 셋째."), ["첫 문장은 이만큼 깁니다.", "둘째.\n셋째."]);
        assert_eq!(parts("네. 둘째 문장입니다. 셋째."), ["네.\n둘째 문장입니다.", "셋째."]);
        assert_eq!(parts("네."), ["네."]);
        // The rest over the limit, and one sentence over it.
        let sentence = format!("{}.", "가".repeat(1000));
        let text = format!("처음 문장은 이만큼 깁니다. {sentence} {sentence} {}", "나".repeat(2000));
        let split = parts(&text);
        assert!(split.len() > 2);
        assert!(split.iter().all(|p| p.len() <= MAX_BYTES && !p.is_empty()));
        let squeeze = |s: &str| s.split_whitespace().collect::<String>();
        assert_eq!(squeeze(&split.concat()), squeeze(&text));
    }
}
