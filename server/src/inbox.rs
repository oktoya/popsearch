//! Files and texts shared from outside the page (the iPhone share sheet),
//! kept in memory until a page takes them. Nothing is written to disk.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::App;

const MAX_ITEMS: usize = 5;
const KEEP: Duration = Duration::from_secs(10 * 60);
const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const MAX_PDF_BYTES: usize = 25 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_OFFICE_BYTES: usize = 25 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 100_000;

const FILENAME_HEADER: &str = "x-popsearch-filename";

const BAD_REQUEST: &str = "요청이 너무 크거나 읽을 수 없습니다.";
const EMPTY: &str = "보낼 내용이 없습니다.";

#[derive(Debug)]
pub enum Content {
    File {
        name: String,
        media_type: String,
        data: Vec<u8>,
    },
    Text(String),
}

#[derive(Debug)]
pub struct Item {
    pub id: u64,
    pub content: Content,
    pub at: Instant,
}

#[derive(Default)]
struct Store {
    last_id: u64,
    items: VecDeque<Item>,
}

/// The caller passes the time, so that tests need no waiting.
#[derive(Default)]
pub struct Inbox {
    store: Mutex<Store>,
}

impl Inbox {
    fn lock(&self, now: Instant) -> MutexGuard<'_, Store> {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.items.retain(|i| now.saturating_duration_since(i.at) < KEEP);
        store
    }

    /// Returns the id of the new item. The oldest item gives way when full.
    pub fn add(&self, content: Content, now: Instant) -> u64 {
        let mut store = self.lock(now);
        while store.items.len() >= MAX_ITEMS {
            store.items.pop_front();
        }
        store.last_id += 1;
        let id = store.last_id;
        store.items.push_back(Item { id, content, at: now });
        id
    }

    /// Drops expired items, so that they do not stay while nobody asks.
    pub fn purge(&self, now: Instant) {
        drop(self.lock(now));
    }

    /// Removes and returns everything, oldest first.
    pub fn take(&self, now: Instant) -> Vec<Item> {
        std::mem::take(&mut self.lock(now).items).into()
    }

    pub fn count(&self, now: Instant) -> usize {
        self.lock(now).items.len()
    }
}

/// An item as `inbox_take` sends it to the page.
pub fn to_json(item: Item) -> Value {
    match item.content {
        Content::File { name, media_type, data } => json!({
            "kind": "file",
            "name": name,
            "mediaType": media_type,
            "data": STANDARD.encode(data),
        }),
        Content::Text(text) => json!({ "kind": "text", "text": text }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Image,
    Pdf,
    Text,
    Office,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Kind::Image => MAX_IMAGE_BYTES,
            Kind::Pdf => MAX_PDF_BYTES,
            Kind::Text => MAX_TEXT_BYTES,
            Kind::Office => MAX_OFFICE_BYTES,
        }
    }

    fn too_large(self) -> &'static str {
        match self {
            Kind::Image => "이미지가 너무 큽니다 (최대 20MB).",
            Kind::Pdf => "PDF가 너무 큽니다 (최대 25MB).",
            Kind::Text => "텍스트 파일이 너무 큽니다 (최대 2MB).",
            Kind::Office => "문서가 너무 큽니다 (최대 25MB).",
        }
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

/// By the content type, falling back to the file extension; office documents
/// are known by the extension only.
fn classify(content_type: &str, name: &str) -> Option<(Kind, String)> {
    let essence = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let ext = extension(name);
    let office = match ext.as_str() {
        "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        "hwpx" => Some("application/hwp+zip"),
        _ => None,
    };
    if let Some(media_type) = office {
        return Some((Kind::Office, media_type.to_string()));
    }
    match essence.as_str() {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/heic" | "image/heif"
        | "image/avif" => {
            return Some((Kind::Image, essence));
        }
        "application/pdf" => return Some((Kind::Pdf, essence)),
        _ if essence.starts_with("text/") => return Some((Kind::Text, essence)),
        _ => {}
    }
    let (kind, media_type) = match ext.as_str() {
        "png" => (Kind::Image, "image/png"),
        "jpg" | "jpeg" => (Kind::Image, "image/jpeg"),
        "gif" => (Kind::Image, "image/gif"),
        "webp" => (Kind::Image, "image/webp"),
        "heic" => (Kind::Image, "image/heic"),
        "heif" => (Kind::Image, "image/heif"),
        "avif" => (Kind::Image, "image/avif"),
        "pdf" => (Kind::Pdf, "application/pdf"),
        "md" => (Kind::Text, "text/markdown"),
        "txt" => (Kind::Text, "text/plain"),
        "csv" => (Kind::Text, "text/csv"),
        "json" => (Kind::Text, "application/json"),
        _ => return None,
    };
    Some((kind, media_type.to_string()))
}

/// By the first bytes: the kind, the media type and the extension to give the name.
fn sniff(data: &[u8]) -> Option<(Kind, &'static str, &'static str)> {
    if data.starts_with(b"\x89PNG") {
        return Some((Kind::Image, "image/png", "png"));
    }
    if data.starts_with(b"\xff\xd8\xff") {
        return Some((Kind::Image, "image/jpeg", "jpg"));
    }
    if data.starts_with(b"GIF8") {
        return Some((Kind::Image, "image/gif", "gif"));
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP".as_slice()) {
        return Some((Kind::Image, "image/webp", "webp"));
    }
    if data.get(4..8) == Some(b"ftyp".as_slice()) {
        return match data.get(8..12)? {
            b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
                Some((Kind::Image, "image/heic", "heic"))
            }
            b"avif" | b"avis" => Some((Kind::Image, "image/avif", "avif")),
            _ => None,
        };
    }
    if data.starts_with(b"%PDF") {
        return Some((Kind::Pdf, "application/pdf", "pdf"));
    }
    None
}

/// The extension as it may be shown and logged: what follows the last dot of a name
/// is not one when it could be a piece of the name itself.
fn plain_extension(name: &str) -> Option<String> {
    let ext = extension(name);
    let plain = (1..=10).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric());
    plain.then_some(ext)
}

/// The name of a raw body sent without one.
fn default_name(content_type: &str) -> String {
    let (stem, ext) = match classify(content_type, "") {
        Some((Kind::Image, media_type)) => {
            let ext = match &media_type["image/".len()..] {
                "jpeg" => "jpg".to_string(),
                other => other.to_string(),
            };
            ("공유한 이미지", ext)
        }
        Some((Kind::Pdf, _)) => ("공유한 파일", "pdf".to_string()),
        Some((Kind::Text, _)) => ("공유한 파일", "txt".to_string()),
        _ => return "공유한 파일".to_string(),
    };
    format!("{stem}.{ext}")
}

/// `None` for an empty file, which is not stored. A file of no known type that
/// reads as text becomes a text item.
fn file_content(
    mut name: String,
    content_type: &str,
    data: &[u8],
) -> Result<Option<(Kind, Content)>, Cow<'static, str>> {
    if data.is_empty() {
        return Ok(None);
    }
    let essence = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let extension = plain_extension(&name);
    // For the error and the log: never the name or the content.
    let shown_type: String = essence.chars().filter(char::is_ascii_graphic).take(100).collect();
    let shown_type = if shown_type.is_empty() { "없음".to_string() } else { shown_type };
    let shown_ext = extension.as_ref().map_or("확장자 없음".to_string(), |e| format!(".{e}"));
    let rejected = |message: Cow<'static, str>| {
        eprintln!("popsearch-server: inbox file rejected (type {shown_type}, extension {shown_ext})");
        Err(message)
    };
    let (kind, media_type) = match classify(content_type, &name) {
        Some(found) => found,
        None => {
            if let Some((kind, media_type, ext)) = sniff(data) {
                if name == "공유한 파일" && kind == Kind::Image {
                    name = "공유한 이미지".to_string();
                }
                name = format!("{name}.{ext}");
                (kind, media_type.to_string())
            } else if essence.is_empty()
                && extension.is_none()
                && !data.contains(&0)
                && std::str::from_utf8(data).is_ok()
            {
                return text_content(data);
            } else {
                let message = format!("지원하지 않는 파일 형식입니다 ({shown_type}, {shown_ext}).");
                return rejected(message.into());
            }
        }
    };
    if data.len() > kind.limit() {
        return rejected(kind.too_large().into());
    }
    let data = data.to_vec();
    Ok(Some((kind, Content::File { name, media_type, data })))
}

/// `None` for a blank text, which is not stored.
fn text_content(data: &[u8]) -> Result<Option<(Kind, Content)>, Cow<'static, str>> {
    let text = std::str::from_utf8(data).map_err(|_| "텍스트를 읽을 수 없습니다.")?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err("텍스트가 너무 깁니다 (최대 100,000자).".into());
    }
    Ok(Some((Kind::Text, Content::Text(text.to_string()))))
}

async fn parse_multipart(request: Request) -> Result<Vec<(Kind, Content)>, Cow<'static, str>> {
    let mut multipart = Multipart::from_request(request, &()).await.map_err(|_| BAD_REQUEST)?;
    let mut parsed = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(|_| BAD_REQUEST)? {
        let content = match field.name() {
            Some("file") => {
                let name = field
                    .file_name()
                    .filter(|n| !n.is_empty())
                    .unwrap_or("공유한 파일")
                    .to_string();
                let content_type = field.content_type().unwrap_or("").to_string();
                let data = field.bytes().await.map_err(|_| BAD_REQUEST)?;
                file_content(name, &content_type, &data)?
            }
            Some("text") => text_content(&field.bytes().await.map_err(|_| BAD_REQUEST)?)?,
            _ => None,
        };
        parsed.extend(content);
        // Only the newest are kept anyway.
        if parsed.len() > MAX_ITEMS {
            parsed.remove(0);
        }
    }
    Ok(parsed)
}

async fn parse(request: Request) -> Result<Vec<(Kind, Content)>, Cow<'static, str>> {
    let headers: HeaderMap = request.headers().clone();
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let essence = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if essence == "multipart/form-data" {
        return parse_multipart(request).await;
    }
    let data = Bytes::from_request(request, &()).await.map_err(|_| BAD_REQUEST)?;
    if data.is_empty() {
        return Err(EMPTY.into());
    }
    if essence == "text/plain" {
        return Ok(text_content(&data)?.into_iter().collect());
    }
    let name = headers
        .get(FILENAME_HEADER)
        .map(|v| percent_encoding::percent_decode(v.as_bytes()).decode_utf8_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| default_name(&content_type));
    Ok(file_content(name, &content_type, &data)?.into_iter().collect())
}

fn failure(message: &str) -> Response {
    let body = json!({ "ok": false, "error": message });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// `POST /api/inbox`. All of a request is stored, or nothing of it.
pub async fn receive(State(app): State<Arc<App>>, request: Request) -> Response {
    let parsed = match parse(request).await {
        Ok(parsed) if parsed.is_empty() => return failure(EMPTY),
        Ok(parsed) => parsed,
        Err(message) => return failure(&message),
    };
    let count = parsed.len();
    let now = Instant::now();
    for (kind, content) in parsed {
        let id = app.inbox.add(content, now);
        eprintln!("popsearch-server: inbox item {id} stored ({kind:?})");
    }
    app.service.hub.broadcast("inbox", Value::Null);
    Json(json!({ "ok": true, "count": count })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::testing::Data;

    fn text(value: &str) -> Content {
        Content::Text(value.to_string())
    }

    fn texts(items: Vec<Item>) -> Vec<String> {
        items
            .into_iter()
            .map(|i| match i.content {
                Content::Text(t) => t,
                Content::File { name, .. } => name,
            })
            .collect()
    }

    #[test]
    fn store_and_take() {
        let inbox = Inbox::default();
        let now = Instant::now();
        inbox.add(text("a"), now);
        let (_, file) = file_content("x.png".into(), "image/png", b"Man").unwrap().unwrap();
        inbox.add(file, now);
        assert_eq!(inbox.count(now), 2);
        let taken: Vec<Value> = inbox.take(now).into_iter().map(to_json).collect();
        assert_eq!(
            taken,
            [
                json!({ "kind": "text", "text": "a" }),
                json!({ "kind": "file", "name": "x.png", "mediaType": "image/png", "data": "TWFu" }),
            ]
        );
        assert_eq!(inbox.count(now), 0);
        assert!(inbox.take(now).is_empty());
    }

    #[test]
    fn the_oldest_is_dropped() {
        let inbox = Inbox::default();
        let now = Instant::now();
        for i in 0..7 {
            inbox.add(text(&i.to_string()), now);
        }
        assert_eq!(texts(inbox.take(now)), ["2", "3", "4", "5", "6"]);
    }

    #[test]
    fn items_expire() {
        let inbox = Inbox::default();
        let start = Instant::now();
        inbox.add(text("old"), start);
        inbox.add(text("new"), start + Duration::from_secs(60));
        assert_eq!(inbox.count(start + KEEP - Duration::from_secs(1)), 2);
        assert_eq!(texts(inbox.take(start + KEEP)), ["new"]);
        inbox.add(text("x"), start);
        assert_eq!(inbox.count(start + KEEP), 0);
    }

    #[test]
    fn purge_removes_expired_items() {
        let inbox = Inbox::default();
        let start = Instant::now();
        inbox.add(text("old"), start);
        inbox.add(text("new"), start + Duration::from_secs(60));
        inbox.purge(start + KEEP);
        // Read without `lock`, which would purge by itself.
        assert_eq!(inbox.store.lock().unwrap().items.len(), 1);
    }

    #[test]
    fn types_and_sizes() {
        let kind = |content_type: &str, name: &str| classify(content_type, name).map(|c| c.0);
        assert_eq!(kind("image/heic", "a"), Some(Kind::Image));
        assert_eq!(kind("application/octet-stream", "a.JPG"), Some(Kind::Image));
        assert_eq!(kind("", "a.pdf"), Some(Kind::Pdf));
        assert_eq!(kind("text/html; charset=utf-8", "a"), Some(Kind::Text));
        assert_eq!(kind("application/json", "a.json"), Some(Kind::Text));
        assert_eq!(kind("application/zip", "a.hwpx"), Some(Kind::Office));
        assert_eq!(kind("application/zip", "a.zip"), None);
        assert_eq!(kind("image/tiff", "a.tiff"), None);

        assert!(file_content("a.zip".into(), "application/zip", b"1").is_err());
        assert!(file_content("a.png".into(), "image/png", b"").unwrap().is_none());
        for (name, limit) in [
            ("a.png", MAX_IMAGE_BYTES),
            ("a.pdf", MAX_PDF_BYTES),
            ("a.txt", MAX_TEXT_BYTES),
            ("a.docx", MAX_OFFICE_BYTES),
        ] {
            let mut data = vec![b'a'; limit];
            assert!(file_content(name.into(), "", &data).is_ok(), "{name}");
            data.push(b'a');
            assert!(file_content(name.into(), "", &data).is_err(), "{name}");
        }

        assert!(text_content("가".repeat(MAX_TEXT_CHARS).as_bytes()).is_ok());
        assert!(text_content("가".repeat(MAX_TEXT_CHARS + 1).as_bytes()).is_err());
        assert!(text_content(b" \n").unwrap().is_none());
        assert_eq!(default_name("image/jpeg"), "공유한 이미지.jpg");
        assert_eq!(default_name("application/pdf"), "공유한 파일.pdf");
    }

    async fn serve(data: &Data) -> (Arc<App>, String) {
        let settings = crate::settings::Store::new(data.0.join("settings.json"));
        let records = data.records();
        let app = Arc::new(App {
            service: crate::service::Service::with_cli(settings.clone(), records.clone(), None),
            records,
            settings,
            auth: None,
            api_key: None,
            http: reqwest::Client::new(),
            upstream: String::new(),
            static_dir: data.0.clone(),
            update_dir: None,
            inbox: Inbox::default(),
            shutdown: tokio::sync::watch::channel(false).1,
            boot: String::new(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/inbox", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, crate::router(app.clone())).into_future());
        (app, url)
    }

    async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let body = response.bytes().await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn multipart_through_the_router() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        app.service.hub.connect("page");
        let body = "--B\r\n\
            Content-Disposition: form-data; name=\"file\"; filename=\"사진.png\"\r\n\
            Content-Type: image/png\r\n\r\n\
            Man\r\n\
            --B\r\n\
            Content-Disposition: form-data; name=\"text\"\r\n\r\n\
            https://example.com/\r\n\
            --B--\r\n";
        let request = || {
            reqwest::Client::new()
                .post(&url)
                .header("content-type", "multipart/form-data; boundary=B")
                .body(body)
        };

        assert_eq!(send(request()).await.0, 403);
        assert_eq!(app.inbox.count(Instant::now()), 0);

        let (status, reply) = send(request().header(crate::CLIENT_HEADER, "shortcut")).await;
        assert_eq!((status, reply), (200, json!({ "ok": true, "count": 2 })));
        let taken: Vec<Value> = app.inbox.take(Instant::now()).into_iter().map(to_json).collect();
        assert_eq!(
            taken,
            [
                json!({ "kind": "file", "name": "사진.png", "mediaType": "image/png", "data": "TWFu" }),
                json!({ "kind": "text", "text": "https://example.com/" }),
            ]
        );
        let events = app.service.hub.events_after("page", 0);
        assert_eq!(events.len(), 1);
        assert!(events[0].data.contains(r#""event":"inbox""#));
    }

    #[test]
    fn types_are_sniffed() {
        let file = |name: &str, content_type: &str, data: &[u8]| {
            file_content(name.into(), content_type, data).map(|c| c.unwrap().1)
        };
        let typed = |name: &str, content_type: &str, data: &[u8]| match file(name, content_type, data)
        {
            Ok(Content::File { name, media_type, .. }) => (name, media_type),
            other => panic!("not a file: {other:?}"),
        };
        for (data, media_type, ext) in [
            (&b"\x89PNG\r\n"[..], "image/png", "png"),
            (b"\xff\xd8\xff\xe0", "image/jpeg", "jpg"),
            (b"GIF89a", "image/gif", "gif"),
            (b"RIFF\0\0\0\0WEBPVP8 ", "image/webp", "webp"),
            (b"\0\0\0\x18ftypheic", "image/heic", "heic"),
            (b"\0\0\0\x18ftypmif1", "image/heic", "heic"),
            (b"\0\0\0\x1cftypavif", "image/avif", "avif"),
        ] {
            for content_type in ["application/octet-stream", ""] {
                assert_eq!(
                    typed("공유한 파일", content_type, data),
                    (format!("공유한 이미지.{ext}"), media_type.to_string())
                );
            }
        }
        assert_eq!(
            typed("photo.tmp", "application/octet-stream", b"\x89PNG").0,
            "photo.tmp.png"
        );
        assert_eq!(
            typed("공유한 파일", "", b"%PDF-1.7"),
            ("공유한 파일.pdf".to_string(), "application/pdf".to_string())
        );
        assert_eq!(typed("a.avif", "", b"x").1, "image/avif");
        // An accepted type stays as sent.
        assert_eq!(typed("a", "image/png", b"\xff\xd8\xff"), ("a".into(), "image/png".into()));

        assert!(matches!(
            file("공유한 파일", "", "첫 줄\n둘째".as_bytes()),
            Ok(Content::Text(t)) if t == "첫 줄\n둘째"
        ));
        let error = |name: &str, content_type: &str, data: &[u8]| {
            file(name, content_type, data).unwrap_err().into_owned()
        };
        assert_eq!(
            error("비밀.ZIP", "application/zip; x=1", b"PK"),
            "지원하지 않는 파일 형식입니다 (application/zip, .zip)."
        );
        assert_eq!(
            error("공유한 파일", "", b"a\0b"),
            "지원하지 않는 파일 형식입니다 (없음, 확장자 없음)."
        );
        assert_eq!(
            error("v1. 비밀", "application/octet-stream", b"abc"),
            "지원하지 않는 파일 형식입니다 (application/octet-stream, 확장자 없음)."
        );
    }

    #[tokio::test]
    async fn raw_bodies() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        let request = |content_type: &str| {
            reqwest::Client::new()
                .post(&url)
                .header(crate::CLIENT_HEADER, "shortcut")
                .header("content-type", content_type)
        };

        let (status, reply) = send(request("text/plain; charset=utf-8").body("첫 줄\n둘째")).await;
        assert_eq!((status, &reply["count"]), (200, &json!(1)));
        let named = request("application/pdf").header(FILENAME_HEADER, "%EB%AC%B8%EC%84%9C.pdf");
        assert_eq!(send(named.body("Man")).await.0, 200);
        assert_eq!(send(request("image/jpeg").body("Man")).await.0, 200);
        assert_eq!(
            texts(app.inbox.take(Instant::now())),
            ["첫 줄\n둘째", "문서.pdf", "공유한 이미지.jpg"]
        );

        for rejected in [request("text/plain"), request("application/zip").body("x")] {
            let (status, reply) = send(rejected).await;
            assert_eq!((status, &reply["ok"]), (400, &json!(false)));
            assert!(reply["error"].is_string());
        }
        assert_eq!(app.inbox.count(Instant::now()), 0);
    }
}
