//! Google Cloud Text-to-Speech (Chirp 3 HD). The sound is asked for over gRPC
//! (`StreamingSynthesize`), which gives it as it is made. Should that fail, the REST way is used:
//! it answers only once the whole sound is made, so the first sentence is asked for on its own,
//! at the same time as the rest.

use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use super::{language, warm_due};

pub const FEMALE: [&str; 1] = ["Erinome"];
pub const MALE: [&str; 1] = ["Zubenelgenubi"];

const DEFAULT_REGION: &str = "asia-northeast1";
const SAMPLE_RATE: u32 = 24000;
/// The service's limit on the text of one request.
const MAX_BYTES: usize = 5000;
/// A first sentence shorter than this takes the next one with it.
const SHORT_CHARS: usize = 12;
const AT_A_TIME: usize = 4;
const STREAMING_PATH: &str = "/google.cloud.texttospeech.v1.TextToSpeech/StreamingSynthesize";
/// `AudioEncoding.PCM`.
const PCM: u64 = 7;
/// No piece of sound comes near this; a longer frame is a broken answer.
const MAX_FRAME: usize = 8 * 1024 * 1024;
/// How long requests go to REST directly after the stream has failed.
const STREAM_PAUSE: Duration = Duration::from_secs(600);

pub struct Google {
    key: String,
    /// Replaced only by tests.
    pub base: String,
    /// Speaks HTTP/2, which gRPC needs; the shared client stays with HTTP/1.1.
    client: reqwest::Client,
    stream_failed_at: Mutex<Option<Instant>>,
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
        let Some(key) = key else {
            return Ok(None);
        };
        // With TLS this offers only `h2`; without (tests) it speaks HTTP/2 straight away.
        let client = reqwest::Client::builder()
            .http2_prior_knowledge()
            .connect_timeout(Duration::from_secs(10))
            // The connection opened ahead must still be there.
            .pool_idle_timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Some(Google {
            key,
            base,
            client,
            stream_failed_at: Mutex::new(None),
            warmed_at: Mutex::new(None),
        }))
    }

    #[cfg(test)]
    pub(super) fn client(&self) -> reqwest::Client {
        self.client.clone()
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.base))
            .header("x-goog-api-key", &self.key)
            .header("User-Agent", "popsearch")
    }

    fn synthesis(
        &self,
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
        self.request(reqwest::Method::POST, "/v1/text:synthesize")
            .header("Content-Type", "application/json")
            .body(body.to_string())
    }

    /// A cheap authenticated request that leaves a connection in the pool: one is enough, since
    /// HTTP/2 carries several requests at once.
    pub(super) fn warm(&self, now: Instant) {
        if !warm_due(&self.warmed_at, now) {
            return;
        }
        let request = self.request(reqwest::Method::GET, "/v1/voices?languageCode=ko-KR");
        tokio::spawn(async move {
            let Ok(mut response) = request.send().await else {
                return;
            };
            // Read to the end so that the connection returns to the pool.
            while let Ok(Some(_)) = response.chunk().await {}
        });
    }

    /// The sound of `text` as PCM, as it is made. 502 when both ways fail before any sound.
    pub(super) async fn speak(&self, text: &str, name: &str, rate: f64) -> Response {
        let locale = language(text);
        let failed_at = *self.stream_failed_at.lock().unwrap_or_else(|e| e.into_inner());
        if streaming_due(failed_at, Instant::now()) {
            match self.stream(text, locale, name, rate).await {
                Ok(response) => return response,
                Err(()) => {
                    *self.stream_failed_at.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Instant::now());
                }
            }
        }
        self.rest(text, locale, name, rate).await
    }

    /// `Err` when the stream fails before any sound.
    async fn stream(&self, text: &str, locale: &str, name: &str, rate: f64) -> Result<Response, ()> {
        let request = self
            .request(reqwest::Method::POST, STREAMING_PATH)
            .header("Content-Type", "application/grpc")
            .header("TE", "trailers")
            .body(streaming_request(text, locale, name, rate));
        let response = request.send().await.map_err(|_| {
            eprintln!("popsearch-server: cannot reach the speech service");
        })?;
        if response.status() != reqwest::StatusCode::OK {
            eprintln!("popsearch-server: speech service status {}", response.status().as_u16());
            return Err(());
        }
        // An answer of headers only, which is how a request is refused.
        if let Some(status) = response.headers().get("grpc-status").filter(|s| *s != "0") {
            log_stream_status(status.to_str().ok());
            return Err(());
        }
        let mut sound = Sound { body: response.into(), buffer: Vec::new(), first: true };
        let Some(first) = sound.next().await? else {
            eprintln!("popsearch-server: the speech service stream ended without sound");
            return Err(());
        };
        // `sound` goes with the body: when the page goes away, the stream is reset.
        let rest = futures_util::stream::unfold(Some(sound), |sound| async move {
            let mut sound = sound?;
            match sound.next().await {
                Ok(piece) => piece.map(|piece| (Ok(piece), Some(sound))),
                Err(()) => Some((Err(std::io::Error::other("speech service failed")), None)),
            }
        });
        let body = futures_util::stream::once(std::future::ready(Ok::<_, std::io::Error>(first)))
            .chain(rest);
        Ok((
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Body::from_stream(body),
        )
            .into_response())
    }

    /// The REST way: part by part in order. 502 when the first part fails.
    async fn rest(&self, text: &str, locale: &str, name: &str, rate: f64) -> Response {
        let requests: Vec<_> = parts(text)
            .iter()
            .map(|part| self.synthesis(part, locale, name, rate))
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

fn streaming_due(failed_at: Option<Instant>, now: Instant) -> bool {
    failed_at.is_none_or(|at| now.saturating_duration_since(at) >= STREAM_PAUSE)
}

fn log_stream_status(status: Option<&str>) {
    eprintln!("popsearch-server: speech service stream status {}", status.unwrap_or("?"));
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// A length-delimited protobuf field: a string or a message.
fn field(out: &mut Vec<u8>, number: u64, content: &[u8]) {
    varint(out, number << 3 | 2);
    varint(out, content.len() as u64);
    out.extend_from_slice(content);
}

/// One gRPC message: not compressed, its length, itself.
fn frame(out: &mut Vec<u8>, message: &[u8]) {
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
}

/// The whole body of a `StreamingSynthesize` request: the configuration, then the texts.
fn streaming_request(text: &str, locale: &str, name: &str, rate: f64) -> Vec<u8> {
    let mut voice = Vec::new();
    field(&mut voice, 1, locale.as_bytes());
    field(&mut voice, 2, format!("{locale}-Chirp3-HD-{name}").as_bytes());
    let mut audio = Vec::new();
    varint(&mut audio, 1 << 3);
    varint(&mut audio, PCM);
    varint(&mut audio, 2 << 3);
    varint(&mut audio, u64::from(SAMPLE_RATE));
    // A double: wire type 1.
    varint(&mut audio, 3 << 3 | 1);
    audio.extend_from_slice(&rate.to_le_bytes());
    let mut config = Vec::new();
    field(&mut config, 1, &voice);
    field(&mut config, 4, &audio);

    let mut body = Vec::new();
    let mut message = Vec::new();
    field(&mut message, 1, &config);
    frame(&mut body, &message);
    for text in pack(&sentences(text)) {
        let mut input = Vec::new();
        field(&mut input, 1, text.as_bytes());
        let mut message = Vec::new();
        field(&mut message, 2, &input);
        frame(&mut body, &message);
    }
    body
}

fn read_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// `audio_content` of a `StreamingSynthesizeResponse`, empty without one; `None` when broken.
fn audio_content(mut message: &[u8]) -> Option<&[u8]> {
    let mut audio: &[u8] = &[];
    while !message.is_empty() {
        let tag = read_varint(&mut message)?;
        let length = match tag & 7 {
            0 => {
                read_varint(&mut message)?;
                0
            }
            1 => 8,
            2 => usize::try_from(read_varint(&mut message)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let content = message.get(..length)?;
        if tag == 1 << 3 | 2 {
            audio = content;
        }
        message = &message[length..];
    }
    Some(audio)
}

/// What follows the header of a WAV file, whatever length the header claims.
fn after_wav_header(wav: &[u8]) -> Option<&[u8]> {
    let mut chunks = wav.get(12..)?;
    loop {
        let id = chunks.get(..4)?;
        let size = u32::from_le_bytes(chunks.get(4..8)?.try_into().ok()?) as usize;
        if id == b"data" {
            return chunks.get(8..);
        }
        // Chunks are padded to an even length.
        chunks = chunks.get(8 + size + size % 2..)?;
    }
}

/// The sound in the answer to a `StreamingSynthesize` request.
struct Sound {
    body: reqwest::Body,
    /// The start of a frame that is not all there yet.
    buffer: Vec<u8>,
    first: bool,
}

impl Sound {
    /// The next piece of sound, `None` at a good end. Only the status is logged.
    async fn next(&mut self) -> Result<Option<Bytes>, ()> {
        let broken = || eprintln!("popsearch-server: unreadable speech service answer");
        loop {
            if let Some(&[compressed, a, b, c, d]) = self.buffer.first_chunk::<5>() {
                let length = u32::from_be_bytes([a, b, c, d]) as usize;
                if compressed != 0 || length > MAX_FRAME {
                    broken();
                    return Err(());
                }
                if let Some(message) = self.buffer.get(5..5 + length) {
                    let mut audio = audio_content(message).ok_or_else(broken)?;
                    if !audio.is_empty() && std::mem::take(&mut self.first) && audio.starts_with(b"RIFF") {
                        audio = after_wav_header(audio).ok_or_else(broken)?;
                    }
                    let piece = Bytes::copy_from_slice(audio);
                    self.buffer.drain(..5 + length);
                    if piece.is_empty() {
                        continue;
                    }
                    return Ok(Some(piece));
                }
            }
            // Not `chunk()`, which passes over the trailers.
            let next = std::future::poll_fn(|cx| Pin::new(&mut self.body).poll_frame(cx)).await;
            let Some(next) = next else {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                broken();
                return Err(());
            };
            let http_frame = next.map_err(|_| {
                eprintln!("popsearch-server: the speech service answer broke off");
            })?;
            match http_frame.into_data() {
                Ok(data) => self.buffer.extend_from_slice(&data),
                Err(other) => {
                    if let Ok(trailers) = other.into_trailers()
                        && let Some(status) = trailers.get("grpc-status").filter(|s| *s != "0")
                    {
                        log_stream_status(status.to_str().ok());
                        return Err(());
                    }
                }
            }
        }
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
    fn streaming_request_bytes() {
        let body = streaming_request("Hi.", "en-US", "Erinome", 1.5);
        let mut expected = Vec::new();
        expected.extend_from_slice(b"\x00\x00\x00\x00\x35");
        // streaming_config
        expected.extend_from_slice(b"\x0a\x33");
        // voice
        expected.extend_from_slice(b"\x0a\x20\x0a\x05en-US\x12\x17en-US-Chirp3-HD-Erinome");
        // streaming_audio_config: PCM, 24000, 1.5
        expected.extend_from_slice(b"\x22\x0f\x08\x07\x10\xc0\xbb\x01\x19\x00\x00\x00\x00\x00\x00\xf8\x3f");
        // input
        expected.extend_from_slice(b"\x00\x00\x00\x00\x07\x12\x05\x0a\x03Hi.");
        assert_eq!(body, expected);

        // A frame for each text of `pack()`.
        let text = format!("{}. {}.", "a".repeat(3000), "b".repeat(3000));
        let body = streaming_request(&text, "en-US", "Erinome", 1.0);
        let mut rest = &body[..];
        let mut frames = 0;
        while !rest.is_empty() {
            let length = u32::from_be_bytes(rest[1..5].try_into().unwrap()) as usize;
            rest = &rest[5 + length..];
            frames += 1;
        }
        assert_eq!(frames, 3);
    }

    #[test]
    fn answer_reading() {
        assert_eq!(audio_content(b"\x0a\x02ab"), Some(&b"ab"[..]));
        // Unknown fields of every wire type are skipped.
        let unknown = b"\x10\x96\x01\x19\0\0\0\0\0\0\0\0\x22\x01z\x2d\0\0\0\0\x0a\x02ab";
        assert_eq!(audio_content(unknown), Some(&b"ab"[..]));
        assert_eq!(audio_content(b""), Some(&b""[..]));
        for bad in [&b"\x0a\x05ab"[..], b"\x0a", b"\x0b", b"\x19\0"] {
            assert_eq!(audio_content(bad), None, "{bad:?}");
        }
        let whole = wav(b"abcd", 1, 24000, 16, true);
        assert_eq!(after_wav_header(&whole), Some(&b"abcd"[..]));
        assert_eq!(after_wav_header(&whole[..whole.len() - 4]), Some(&b""[..]));
        assert_eq!(after_wav_header(b"RIFF"), None);
    }

    #[test]
    fn streaming_paused_for_ten_minutes() {
        let failed = Instant::now();
        assert!(streaming_due(None, failed));
        assert!(!streaming_due(Some(failed), failed));
        assert!(!streaming_due(Some(failed), failed + Duration::from_secs(599)));
        assert!(streaming_due(Some(failed), failed + Duration::from_secs(600)));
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
