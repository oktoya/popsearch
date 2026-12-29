//! Reading aloud with a cloud voice: text in, PCM sound out, streamed.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::App;
use crate::api::error_reply;

const MAX_CHARS: usize = 3000;
const DEFAULT_REGION: &str = "koreacentral";
const WARM_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    Female,
    Male,
}

#[derive(Deserialize)]
struct Speak {
    text: String,
    voice: Voice,
    /// Speaking speed, 1.0 being the voice's own.
    #[serde(default = "normal_rate")]
    rate: f64,
}

fn normal_rate() -> f64 {
    1.0
}

/// The cloud voice service. Everything specific to Azure is in this `impl`;
/// a second service would sit beside it.
pub struct Tts {
    key: String,
    /// Replaced only by tests.
    pub base: String,
    warmed_at: Mutex<Option<Instant>>,
}

impl Tts {
    /// `None` without a key: the feature is off. A bad region is an error either way.
    pub fn from_values(key: Option<String>, region: Option<String>) -> Result<Option<Tts>, String> {
        let region = region.unwrap_or_else(|| DEFAULT_REGION.to_string());
        let valid = !region.is_empty()
            && region.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if !valid {
            return Err(format!(
                "POPSEARCH_AZURE_SPEECH_REGION must be lowercase letters and digits, got {region:?}."
            ));
        }
        Ok(key.map(|key| Tts {
            key,
            base: format!("https://{region}.tts.speech.microsoft.com"),
            warmed_at: Mutex::new(None),
        }))
    }

    fn request(&self, http: &reqwest::Client, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        http.request(method, format!("{}{path}", self.base))
            .header("Ocp-Apim-Subscription-Key", &self.key)
            .header("User-Agent", "popsearch")
    }

    fn synthesis(&self, http: &reqwest::Client, text: &str, voice: Voice, rate: f64) -> reqwest::RequestBuilder {
        self.request(http, reqwest::Method::POST, "/cognitiveservices/v1")
            .header("Content-Type", "application/ssml+xml")
            .header("X-Microsoft-OutputFormat", "raw-24khz-16bit-mono-pcm")
            .body(ssml(text, voice, rate))
    }

    /// A cheap authenticated request that leaves a connection in the pool.
    fn warming(&self, http: &reqwest::Client) -> reqwest::RequestBuilder {
        self.request(http, reqwest::Method::GET, "/cognitiveservices/voices/list")
    }

    /// True at most once in `WARM_INTERVAL`.
    fn warm_due(&self, now: Instant) -> bool {
        let mut last = self.warmed_at.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| now.saturating_duration_since(at) < WARM_INTERVAL) {
            return false;
        }
        *last = Some(now);
        true
    }
}

/// As `language()` in `src/speak.ts`.
fn language(text: &str) -> &'static str {
    let hangul = |c: char| {
        matches!(c,
            '\u{1100}'..='\u{11FF}' | '\u{302E}'..='\u{302F}' | '\u{3131}'..='\u{318E}'
            | '\u{3200}'..='\u{321E}' | '\u{3260}'..='\u{327E}' | '\u{A960}'..='\u{A97C}'
            | '\u{AC00}'..='\u{D7A3}' | '\u{D7B0}'..='\u{D7C6}' | '\u{D7CB}'..='\u{D7FB}'
            | '\u{FFA0}'..='\u{FFDC}')
    };
    let kana = |c: char| {
        matches!(c,
            '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309F}' | '\u{30A1}'..='\u{30FA}'
            | '\u{30FD}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{32D0}'..='\u{32FE}'
            | '\u{3300}'..='\u{3357}' | '\u{FF66}'..='\u{FF6F}' | '\u{FF71}'..='\u{FF9D}'
            | '\u{1B000}'..='\u{1B167}')
    };
    if text.chars().any(hangul) {
        "ko-KR"
    } else if text.chars().any(kana) {
        "ja-JP"
    } else {
        "en-US"
    }
}

fn voice_name(language: &str, voice: Voice) -> &'static str {
    match (language, voice) {
        ("ko-KR", Voice::Female) => "ko-KR-SoonBokNeural",
        ("ko-KR", Voice::Male) => "ko-KR-HyunsuNeural",
        ("ja-JP", Voice::Female) => "ja-JP-NanamiNeural",
        ("ja-JP", Voice::Male) => "ja-JP-KeitaNeural",
        (_, Voice::Female) => "en-US-JennyNeural",
        (_, Voice::Male) => "en-US-GuyNeural",
    }
}

/// Text as XML content; characters that XML 1.0 does not allow are dropped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'.. => {
                out.push(c)
            }
            _ => {}
        }
    }
    out
}

fn ssml(text: &str, voice: Voice, rate: f64) -> String {
    let language = language(text);
    let percent = ((rate - 1.0) * 100.0).round() as i32;
    let mut content = escape(text);
    if percent != 0 {
        content = format!("<prosody rate=\"{percent:+}%\">{content}</prosody>");
    }
    format!(
        "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xml:lang=\"{language}\">\
         <voice name=\"{}\">{}</voice></speak>",
        voice_name(language, voice),
        content
    )
}

/// `POST /api/tts`. Neither the key nor the text is ever logged.
pub async fn speak(State(app): State<Arc<App>>, body: Result<Bytes, BytesRejection>) -> Response {
    let Some(tts) = &app.tts else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(Speak { text, voice, rate }) = body.ok().and_then(|b| serde_json::from_slice(&b).ok()) else {
        return error_reply(StatusCode::BAD_REQUEST, "잘못된 요청입니다.");
    };
    if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
        return error_reply(StatusCode::BAD_REQUEST, "읽을 글이 없거나 너무 깁니다.");
    }
    if !(0.5..=2.0).contains(&rate) {
        return error_reply(StatusCode::BAD_REQUEST, "잘못된 요청입니다.");
    }
    let upstream = match tts.synthesis(&app.http, &text, voice, rate).send().await {
        Ok(upstream) if upstream.status() == reqwest::StatusCode::OK => upstream,
        Ok(upstream) => {
            eprintln!("popsearch-server: speech service status {}", upstream.status().as_u16());
            return StatusCode::BAD_GATEWAY.into_response();
        }
        Err(_) => {
            eprintln!("popsearch-server: cannot reach the speech service");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    // Passed on as it comes; dropped, and so stopped, when the page goes away.
    (
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Body::from_stream(upstream.bytes_stream()),
    )
        .into_response()
}

/// `POST /api/tts/warm`: opens the connection ahead of the text. The body is not read.
pub async fn warm(State(app): State<Arc<App>>) -> StatusCode {
    if let Some(tts) = &app.tts
        && tts.warm_due(Instant::now())
    {
        let request = tts.warming(&app.http);
        tokio::spawn(async move {
            let Ok(mut response) = request.send().await else {
                return;
            };
            // Read to the end so that the connection returns to the pool.
            while let Ok(Some(_)) = response.chunk().await {}
        });
    }
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::Request;
    use axum::routing::any;
    use futures_util::StreamExt;
    use serde_json::json;
    use tokio::sync::mpsc;

    fn app(tts: Option<Tts>) -> Arc<App> {
        let dir = std::env::temp_dir().join("popsearch-no-such-dir");
        let settings = crate::settings::Store::new(dir.join("settings.json"));
        let records = Arc::new(crate::records::Records::new(
            crate::history::open_at(std::path::Path::new(":memory:")).unwrap(),
            &dir,
        ));
        Arc::new(App {
            service: crate::service::Service::with_cli(settings.clone(), records.clone(), None),
            records,
            settings,
            auth: None,
            api_key: None,
            tts,
            http: reqwest::Client::new(),
            upstream: String::new(),
            static_dir: dir,
            update_dir: None,
            inbox: Default::default(),
            mic: Default::default(),
            shutdown: tokio::sync::watch::channel(false).1,
            boot: String::new(),
        })
    }

    fn tts(base: String) -> Tts {
        let mut tts = Tts::from_values(Some("test-key".to_string()), None).unwrap().unwrap();
        tts.base = base;
        tts
    }

    async fn serve(mock: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, mock).into_future());
        base
    }

    async fn ask(app: Arc<App>, body: serde_json::Value) -> Response {
        speak(State(app), Ok(Bytes::from(body.to_string()))).await
    }

    #[test]
    fn config() {
        assert!(Tts::from_values(None, None).unwrap().is_none());
        let tts = Tts::from_values(Some("k".into()), None).unwrap().unwrap();
        assert_eq!(tts.base, "https://koreacentral.tts.speech.microsoft.com");
        let tts = Tts::from_values(Some("k".into()), Some("eastus2".into())).unwrap().unwrap();
        assert_eq!(tts.base, "https://eastus2.tts.speech.microsoft.com");
        for bad in ["East US", "a.b", "x/y", "a-b", ""] {
            assert!(Tts::from_values(None, Some(bad.into())).is_err(), "{bad}");
        }
    }

    #[test]
    fn escaping() {
        assert_eq!(
            escape("a<b>&\"c'\u{0}\u{1b}\u{FFFE}\n가😀"),
            "a&lt;b&gt;&amp;&quot;c&apos;\n가😀"
        );
    }

    #[test]
    fn voice_choice() {
        for (text, female, male) in [
            ("안녕 hello", "ko-KR-SoonBokNeural", "ko-KR-HyunsuNeural"),
            ("こんにちは", "ja-JP-NanamiNeural", "ja-JP-KeitaNeural"),
            ("コーヒー", "ja-JP-NanamiNeural", "ja-JP-KeitaNeural"),
            ("hello 123", "en-US-JennyNeural", "en-US-GuyNeural"),
        ] {
            assert_eq!(voice_name(language(text), Voice::Female), female);
            assert_eq!(voice_name(language(text), Voice::Male), male);
        }
    }

    #[test]
    fn speaking_rate() {
        for (rate, percent) in [(0.5, "-50%"), (1.1, "+10%"), (1.2, "+20%"), (1.7, "+70%"), (2.0, "+100%")] {
            let ssml = ssml("a<b", Voice::Male, rate);
            let expected = format!("\"><prosody rate=\"{percent}\">a&lt;b</prosody></voice>");
            assert!(ssml.contains(&expected), "{ssml}");
        }
        assert!(!ssml("hi", Voice::Male, 1.0).contains("prosody"));
    }

    #[test]
    fn warm_not_twice_in_a_row() {
        let tts = tts(String::new());
        let start = Instant::now();
        assert!(tts.warm_due(start));
        assert!(!tts.warm_due(start + WARM_INTERVAL - Duration::from_millis(1)));
        assert!(tts.warm_due(start + WARM_INTERVAL));
    }

    #[tokio::test]
    async fn request_as_it_arrives_upstream() {
        let (seen_tx, mut seen) = mpsc::unbounded_channel();
        let mock = Router::new().route(
            "/{*path}",
            any(move |request: Request| async move {
                let (parts, body) = request.into_parts();
                let body = axum::body::to_bytes(body, 4096).await.unwrap();
                seen_tx.send((parts, body)).unwrap();
                "pcm"
            }),
        );
        let base = serve(mock).await;
        let response = ask(app(Some(tts(base))), json!({ "text": "가 < 나", "voice": "male", "rate": 1.2 })).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/octet-stream");
        let (parts, body) = seen.recv().await.unwrap();
        assert_eq!(parts.method, "POST");
        assert_eq!(parts.uri, "/cognitiveservices/v1");
        assert_eq!(parts.headers["ocp-apim-subscription-key"], "test-key");
        assert_eq!(parts.headers["content-type"], "application/ssml+xml");
        assert_eq!(parts.headers["x-microsoft-outputformat"], "raw-24khz-16bit-mono-pcm");
        assert_eq!(parts.headers["user-agent"], "popsearch");
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("<voice name=\"ko-KR-HyunsuNeural\"><prosody rate=\"+20%\">가 &lt; 나</prosody></voice>"), "{body}");
        assert!(body.contains("xml:lang=\"ko-KR\""), "{body}");
    }

    #[tokio::test]
    async fn the_first_chunk_arrives_before_the_upstream_ends() {
        let (chunks, receiver) = mpsc::unbounded_channel::<&'static str>();
        let receiver = Arc::new(Mutex::new(Some(receiver)));
        let mock = Router::new().route(
            "/{*path}",
            any(move || async move {
                let receiver = receiver.lock().unwrap().take().unwrap();
                Body::from_stream(futures_util::stream::unfold(receiver, |mut r| async move {
                    let chunk = r.recv().await?;
                    Some((Ok::<_, std::io::Error>(chunk), r))
                }))
            }),
        );
        let base = serve(mock).await;
        chunks.send("first").unwrap();
        let response = ask(app(Some(tts(base))), json!({ "text": "hi", "voice": "female" })).await;
        let mut stream = response.into_body().into_data_stream();
        let limit = Duration::from_secs(5);
        let first = tokio::time::timeout(limit, stream.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(first, "first");
        chunks.send("last").unwrap();
        drop(chunks);
        let last = tokio::time::timeout(limit, stream.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(last, "last");
        assert!(tokio::time::timeout(limit, stream.next()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn without_a_key_is_404() {
        let response = ask(app(None), json!({ "text": "hi", "voice": "female" })).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(warm(State(app(None))).await, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn bad_requests_are_400() {
        let app = app(Some(tts(String::new())));
        for body in [
            json!({ "text": " ", "voice": "female" }),
            json!({ "text": "가".repeat(MAX_CHARS + 1), "voice": "female" }),
            json!({ "text": "hi", "voice": "child" }),
            json!({ "text": "hi" }),
            json!({ "text": "hi", "voice": "female", "rate": 0.49 }),
            json!({ "text": "hi", "voice": "female", "rate": 2.01 }),
            json!({ "text": "hi", "voice": "female", "rate": "1.2" }),
            json!({ "text": "hi", "voice": "female", "rate": null }),
        ] {
            assert_eq!(ask(app.clone(), body).await.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn upstream_failure_is_502() {
        let mock = Router::new().route("/{*path}", any(|| async { StatusCode::UNAUTHORIZED }));
        let base = serve(mock).await;
        let response = ask(app(Some(tts(base))), json!({ "text": "hi", "voice": "female" })).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    }
}
