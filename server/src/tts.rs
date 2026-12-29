//! Reading aloud with a cloud voice: text in, PCM sound out, streamed.

mod google;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use self::google::Google;
use crate::App;
use crate::api::error_reply;

const MAX_CHARS: usize = 3000;
const DEFAULT_REGION: &str = "koreacentral";
const WARM_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    Female,
    Male,
}

const AZURE_VOICES: [(&str, &str, Voice); 2] = [
    ("azure-hyunsu", "Hyunsu", Voice::Male),
    ("azure-soonbok", "SoonBok", Voice::Female),
];

/// One entry of the `tts_voices` command.
#[derive(Serialize)]
pub struct VoiceInfo {
    id: String,
    name: &'static str,
    service: &'static str,
    gender: Voice,
}

/// A voice id of a service that has a key.
enum Choice<'a> {
    Azure(&'a Azure, Voice),
    Google(&'a Google, &'static str),
}

#[derive(Deserialize)]
struct Speak {
    text: String,
    voice: String,
    /// Speaking speed, 1.0 being the voice's own.
    #[serde(default = "normal_rate")]
    rate: f64,
}

fn normal_rate() -> f64 {
    1.0
}

/// The cloud voice services that have a key; at least one.
pub struct Tts {
    azure: Option<Azure>,
    google: Option<Google>,
}

impl Tts {
    /// `None` without any key: the feature is off. A bad region is an error either way.
    pub fn from_values(
        azure_key: Option<String>,
        azure_region: Option<String>,
        google_key: Option<String>,
        google_region: Option<String>,
    ) -> Result<Option<Tts>, String> {
        let azure = Azure::from_values(azure_key, azure_region)?;
        let google = Google::from_values(google_key, google_region)?;
        Ok((azure.is_some() || google.is_some()).then_some(Tts { azure, google }))
    }

    /// Azure's first.
    pub fn voices(&self) -> Vec<VoiceInfo> {
        let mut voices = Vec::new();
        if self.azure.is_some() {
            voices.extend(AZURE_VOICES.iter().map(|&(id, name, gender)| VoiceInfo {
                id: id.to_string(),
                name,
                service: "Azure",
                gender,
            }));
        }
        if self.google.is_some() {
            let female = google::FEMALE.iter().map(|&name| (name, Voice::Female));
            let male = google::MALE.iter().map(|&name| (name, Voice::Male));
            voices.extend(female.chain(male).map(|(name, gender)| VoiceInfo {
                id: google_id(name),
                name,
                service: "Google",
                gender,
            }));
        }
        voices
    }

    fn choice(&self, id: &str) -> Option<Choice<'_>> {
        if let Some(&(_, _, voice)) = AZURE_VOICES.iter().find(|v| v.0 == id) {
            return self.azure.as_ref().map(|azure| Choice::Azure(azure, voice));
        }
        let name = google::FEMALE.iter().chain(&google::MALE).find(|&&name| google_id(name) == id)?;
        self.google.as_ref().map(|google| Choice::Google(google, name))
    }
}

fn google_id(name: &str) -> String {
    format!("google-{}", name.to_ascii_lowercase())
}

/// True at most once in `WARM_INTERVAL` for one service.
fn warm_due(warmed_at: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let mut last = warmed_at.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| now.saturating_duration_since(at) < WARM_INTERVAL) {
        return false;
    }
    *last = Some(now);
    true
}

pub struct Azure {
    key: String,
    /// Replaced only by tests.
    pub base: String,
    warmed_at: Mutex<Option<Instant>>,
}

impl Azure {
    /// `None` without a key. A bad region is an error either way.
    fn from_values(key: Option<String>, region: Option<String>) -> Result<Option<Azure>, String> {
        let region = region.unwrap_or_else(|| DEFAULT_REGION.to_string());
        let valid = !region.is_empty()
            && region.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if !valid {
            return Err(format!(
                "POPSEARCH_AZURE_SPEECH_REGION must be lowercase letters and digits, got {region:?}."
            ));
        }
        Ok(key.map(|key| Azure {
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

    async fn speak(&self, http: &reqwest::Client, text: &str, voice: Voice, rate: f64) -> Response {
        let upstream = match self.synthesis(http, text, voice, rate).send().await {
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

    fn warm(&self, http: &reqwest::Client, now: Instant) {
        if !warm_due(&self.warmed_at, now) {
            return;
        }
        let request = self.warming(http);
        tokio::spawn(async move {
            let Ok(mut response) = request.send().await else {
                return;
            };
            // Read to the end so that the connection returns to the pool.
            while let Ok(Some(_)) = response.chunk().await {}
        });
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
    match tts.choice(&voice) {
        Some(Choice::Azure(azure, voice)) => azure.speak(&app.http, &text, voice, rate).await,
        Some(Choice::Google(google, name)) => google.speak(&app.http, &text, name, rate).await,
        None => error_reply(StatusCode::BAD_REQUEST, "잘못된 요청입니다."),
    }
}

#[derive(Deserialize)]
struct Warm {
    voice: String,
}

/// `POST /api/tts/warm`: opens the connection to that voice's service ahead of the text.
pub async fn warm(State(app): State<Arc<App>>, body: Result<Bytes, BytesRejection>) -> StatusCode {
    let asked: Option<Warm> = body.ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let (Some(tts), Some(Warm { voice })) = (&app.tts, asked) {
        match tts.choice(&voice) {
            Some(Choice::Azure(azure, _)) => azure.warm(&app.http, Instant::now()),
            Some(Choice::Google(google, _)) => google.warm(&app.http, Instant::now()),
            None => {}
        }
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
        let mut tts = Tts::from_values(Some("test-key".to_string()), None, None, None).unwrap().unwrap();
        tts.azure.as_mut().unwrap().base = base;
        tts
    }

    fn google_tts(base: String) -> Tts {
        let mut tts = Tts::from_values(None, None, Some("google-key".to_string()), None).unwrap().unwrap();
        tts.google.as_mut().unwrap().base = base;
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
        let azure = |key: Option<&str>, region: Option<&str>| {
            Azure::from_values(key.map(String::from), region.map(String::from))
        };
        assert!(Tts::from_values(None, None, None, None).unwrap().is_none());
        assert_eq!(azure(Some("k"), None).unwrap().unwrap().base, "https://koreacentral.tts.speech.microsoft.com");
        assert_eq!(azure(Some("k"), Some("eastus2")).unwrap().unwrap().base, "https://eastus2.tts.speech.microsoft.com");
        for bad in ["East US", "a.b", "x/y", "a-b", ""] {
            assert!(Tts::from_values(None, Some(bad.into()), None, None).is_err(), "{bad}");
            assert!(azure(None, Some(bad)).is_err(), "{bad}");
        }
        assert!(Tts::from_values(None, None, None, Some("A".into())).is_err());
        let both = Tts::from_values(Some("a".into()), None, Some("g".into()), None).unwrap().unwrap();
        assert!(both.azure.is_some() && both.google.is_some());
    }

    #[test]
    fn voice_ids() {
        let both = Tts::from_values(Some("a".into()), None, Some("g".into()), None).unwrap().unwrap();
        let voices = serde_json::to_value(both.voices()).unwrap();
        let voices = voices.as_array().unwrap();
        assert_eq!(voices.len(), 32);
        assert_eq!(voices[0], json!({ "id": "azure-hyunsu", "name": "Hyunsu", "service": "Azure", "gender": "male" }));
        assert_eq!(voices[1]["id"], "azure-soonbok");
        assert_eq!(voices[2], json!({ "id": "google-achernar", "name": "Achernar", "service": "Google", "gender": "female" }));
        assert_eq!(voices[31]["id"], "google-zubenelgenubi");
        assert!(voices.iter().all(|v| both.choice(v["id"].as_str().unwrap()).is_some()));

        let azure = tts(String::new());
        assert_eq!(azure.voices().len(), 2);
        assert!(azure.choice("google-kore").is_none());
        let google = google_tts(String::new());
        assert_eq!(google.voices().len(), 30);
        assert!(google.choice("azure-hyunsu").is_none());
        for unknown in ["female", "google-Kore", "google-", ""] {
            assert!(both.choice(unknown).is_none(), "{unknown}");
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
        let warmed_at = Mutex::new(None);
        let start = Instant::now();
        assert!(warm_due(&warmed_at, start));
        assert!(!warm_due(&warmed_at, start + WARM_INTERVAL - Duration::from_millis(1)));
        assert!(warm_due(&warmed_at, start + WARM_INTERVAL));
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
        let response = ask(app(Some(tts(base))), json!({ "text": "가 < 나", "voice": "azure-hyunsu", "rate": 1.2 })).await;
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
        let response = ask(app(Some(tts(base))), json!({ "text": "hi", "voice": "azure-soonbok" })).await;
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
        let response = ask(app(None), json!({ "text": "hi", "voice": "azure-soonbok" })).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = Ok(Bytes::from(r#"{"voice":"azure-soonbok"}"#));
        assert_eq!(warm(State(app(None)), body).await, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn bad_requests_are_400() {
        let app = app(Some(tts(String::new())));
        for body in [
            json!({ "text": " ", "voice": "azure-soonbok" }),
            json!({ "text": "가".repeat(MAX_CHARS + 1), "voice": "azure-soonbok" }),
            json!({ "text": "hi", "voice": "child" }),
            json!({ "text": "hi", "voice": "female" }),
            json!({ "text": "hi", "voice": "google-kore" }),
            json!({ "text": "hi" }),
            json!({ "text": "hi", "voice": "azure-soonbok", "rate": 0.49 }),
            json!({ "text": "hi", "voice": "azure-soonbok", "rate": 2.01 }),
            json!({ "text": "hi", "voice": "azure-soonbok", "rate": "1.2" }),
            json!({ "text": "hi", "voice": "azure-soonbok", "rate": null }),
        ] {
            assert_eq!(ask(app.clone(), body).await.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn upstream_failure_is_502() {
        let mock = Router::new().route("/{*path}", any(|| async { StatusCode::UNAUTHORIZED }));
        let base = serve(mock).await;
        let response = ask(app(Some(tts(base))), json!({ "text": "hi", "voice": "azure-soonbok" })).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    }

    const LIMIT: Duration = Duration::from_secs(5);

    /// What the service would answer: the text itself, padded to an even length, as samples.
    fn answer(text: &str) -> String {
        use base64::Engine;
        let mut samples = text.as_bytes().to_vec();
        if samples.len() % 2 == 1 {
            samples.push(b' ');
        }
        let wav = google::tests::wav(&samples, 1, 24000, 16, true);
        json!({ "audioContent": base64::engine::general_purpose::STANDARD.encode(wav) }).to_string()
    }

    /// Answers a part once `gate` lets the one with "second" in it through; `fail` picks
    /// the parts that get a 500.
    async fn google_mock(gate: Arc<tokio::sync::Notify>, fail: &'static str) -> String {
        let mock = Router::new().route(
            "/{*path}",
            any(move |body: String| {
                let gate = gate.clone();
                async move {
                    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
                    let text = body["input"]["text"].as_str().unwrap().to_string();
                    if text.contains("second") {
                        gate.notified().await;
                    }
                    if !fail.is_empty() && text.contains(fail) {
                        return (StatusCode::INTERNAL_SERVER_ERROR, String::new());
                    }
                    (StatusCode::OK, answer(&text))
                }
            }),
        );
        serve(mock).await
    }

    const TWO_PARTS: &str = "The first sentence. The second one.";

    async fn google_ask(base: String) -> Response {
        ask(app(Some(google_tts(base))), json!({ "text": TWO_PARTS, "voice": "google-kore" })).await
    }

    async fn next(stream: &mut axum::body::BodyDataStream) -> Option<Result<Bytes, axum::Error>> {
        tokio::time::timeout(LIMIT, stream.next()).await.unwrap()
    }

    #[tokio::test]
    async fn google_request_as_it_arrives() {
        let (seen_tx, mut seen) = mpsc::unbounded_channel();
        let mock = Router::new().route(
            "/{*path}",
            any(move |request: Request| async move {
                let (parts, body) = request.into_parts();
                let body = axum::body::to_bytes(body, 4096).await.unwrap();
                seen_tx.send((parts, body)).unwrap();
                answer("ok")
            }),
        );
        let base = serve(mock).await;
        let response = ask(
            app(Some(google_tts(base))),
            json!({ "text": "안녕 \"<&", "voice": "google-puck", "rate": 1.2 }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/octet-stream");
        assert_eq!(axum::body::to_bytes(response.into_body(), 4096).await.unwrap(), "ok");
        let (parts, body) = seen.recv().await.unwrap();
        assert_eq!(parts.method, "POST");
        assert_eq!(parts.uri, "/v1/text:synthesize");
        assert_eq!(parts.headers["x-goog-api-key"], "google-key");
        assert_eq!(parts.headers["content-type"], "application/json");
        assert_eq!(parts.headers["user-agent"], "popsearch");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({
                "input": { "text": "안녕 \"<&" },
                "voice": { "languageCode": "ko-KR", "name": "ko-KR-Chirp3-HD-Puck" },
                "audioConfig": { "audioEncoding": "LINEAR16", "sampleRateHertz": 24000, "speakingRate": 1.2 },
            })
        );
    }

    #[tokio::test]
    async fn google_first_part_arrives_before_the_second_is_done() {
        let gate = Arc::new(tokio::sync::Notify::new());
        let response = google_ask(google_mock(gate.clone(), "").await).await;
        let mut stream = response.into_body().into_data_stream();
        assert_eq!(next(&mut stream).await.unwrap().unwrap(), "The first sentence. ");
        gate.notify_one();
        assert_eq!(next(&mut stream).await.unwrap().unwrap(), "The second one. ");
        assert!(next(&mut stream).await.is_none());
    }

    #[tokio::test]
    async fn google_parts_stay_in_order_when_the_second_answers_first() {
        // The first answer waits until the second has been given.
        let gate = Arc::new(tokio::sync::Notify::new());
        let mock = Router::new().route(
            "/{*path}",
            any(move |body: String| {
                let gate = gate.clone();
                async move {
                    let text = if body.contains("second") { "two" } else { "one!" };
                    if text == "two" {
                        gate.notify_one();
                    } else {
                        gate.notified().await;
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    answer(text)
                }
            }),
        );
        let base = serve(mock).await;
        let response = tokio::time::timeout(LIMIT, google_ask(base)).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(body, "one!two ");
    }

    #[tokio::test]
    async fn google_errors() {
        let open = || {
            let gate = Arc::new(tokio::sync::Notify::new());
            gate.notify_one();
            gate
        };
        let response = google_ask(google_mock(open(), "first").await).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);

        let response = google_ask(google_mock(open(), "second").await).await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut stream = response.into_body().into_data_stream();
        assert!(next(&mut stream).await.unwrap().is_ok());
        assert!(next(&mut stream).await.unwrap().is_err());

        for reply in ["not json", r#"{"audioContent":"@@"}"#, r#"{"audioContent":"UklGRg=="}"#] {
            let mock = Router::new().route("/{*path}", any(move || async move { reply }));
            let response = google_ask(serve(mock).await).await;
            assert_eq!(response.status(), StatusCode::BAD_GATEWAY, "{reply}");
        }
    }

    #[tokio::test]
    async fn warming_by_voice() {
        let (seen_tx, mut seen) = mpsc::unbounded_channel();
        let mock = Router::new().route(
            "/{*path}",
            any(move |request: Request| async move {
                seen_tx.send(request.uri().to_string()).unwrap();
                "[]"
            }),
        );
        let base = serve(mock).await;
        let app = app(Some(google_tts(base)));
        let warm_with = |body: &'static str| warm(State(app.clone()), Ok(Bytes::from(body)));
        for nothing in ["", "{}", r#"{"voice":"azure-hyunsu"}"#, r#"{"voice":"x"}"#] {
            assert_eq!(warm_with(nothing).await, StatusCode::NO_CONTENT);
        }
        for _ in 0..2 {
            assert_eq!(warm_with(r#"{"voice":"google-kore"}"#).await, StatusCode::NO_CONTENT);
        }
        for _ in 0..2 {
            let uri = tokio::time::timeout(LIMIT, seen.recv()).await.unwrap().unwrap();
            assert_eq!(uri, "/v1/voices?languageCode=ko-KR");
        }
        assert!(tokio::time::timeout(Duration::from_millis(200), seen.recv()).await.is_err());
    }
}
