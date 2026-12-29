//! Files and texts shared from outside the page (the iPhone share sheet),
//! kept in memory until a page takes them. Nothing is written to disk.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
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
const PAGE_URL_HEADER: &str = "x-popsearch-url";

const BAD_REQUEST: &str = "요청이 너무 크거나 읽을 수 없습니다.";
const EMPTY: &str = "보낼 내용이 없습니다.";
const NO_PAGE_URL: &str = "링크 페이지에서 주소를 찾지 못했습니다.";

const FETCH_TIMEOUT: Duration = Duration::from_secs(8);
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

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
    /// Lets links reach loopback and private addresses. Only tests turn it on.
    allow_private: bool,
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

/// The content type without its parameters, in lower case.
fn essence_of(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// The content type as it may be shown and logged.
fn shown_type(content_type: &str) -> String {
    let shown: String =
        essence_of(content_type).chars().filter(char::is_ascii_graphic).take(100).collect();
    if shown.is_empty() { "없음".to_string() } else { shown }
}

/// The error for a file of no accepted type. Logs the type and the extension,
/// never the name or the content.
fn unsupported(content_type: &str, extension: Option<&str>) -> Cow<'static, str> {
    let shown_type = shown_type(content_type);
    let shown_ext = extension.map_or("확장자 없음".to_string(), |e| format!(".{e}"));
    eprintln!("popsearch-server: inbox file rejected (type {shown_type}, extension {shown_ext})");
    format!("지원하지 않는 파일 형식입니다 ({shown_type}, {shown_ext}).").into()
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
    let essence = essence_of(content_type);
    let extension = plain_extension(&name);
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
                return Err(unsupported(content_type, extension.as_deref()));
            }
        }
    };
    if data.len() > kind.limit() {
        let shown_type = shown_type(content_type);
        let size = data.len();
        eprintln!("popsearch-server: inbox file too large (type {shown_type}, {kind:?}, {size} bytes)");
        return Err(kind.too_large().into());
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

/// What a request holds, before links are followed.
#[derive(Debug)]
enum Parsed {
    Ready(Kind, Content),
    /// A text that is one http(s) address and nothing else.
    Link(String),
}

fn ready((kind, content): (Kind, Content)) -> Parsed {
    Parsed::Ready(kind, content)
}

fn is_single_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && url::Url::parse(text).is_ok()
}

/// `None` for a blank text. A lone address becomes a link to follow.
fn text_or_link(data: &[u8]) -> Result<Option<Parsed>, Cow<'static, str>> {
    Ok(text_content(data)?.map(|(kind, content)| match content {
        Content::Text(text) if is_single_url(text.trim()) => Parsed::Link(text.trim().to_string()),
        content => Parsed::Ready(kind, content),
    }))
}

/// Whether `text` holds the tag `open` (`<` and a lowercase name), in any case.
fn has_tag(text: &[u8], open: &str) -> bool {
    text.windows(open.len() + 1).any(|w| {
        let (tag, after) = w.split_at(open.len());
        tag.eq_ignore_ascii_case(open.as_bytes())
            && (after[0].is_ascii_whitespace() || after[0] == b'>' || after[0] == b'/')
    })
}

/// By the content type, or by how the body begins.
fn is_html(content_type: &str, data: &[u8]) -> bool {
    let essence = essence_of(content_type);
    if essence == "text/html" || essence == "application/xhtml+xml" {
        return true;
    }
    if sniff(data).is_some() || data.contains(&0) {
        return false;
    }
    let start = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data).trim_ascii_start();
    let begins = |prefix: &str| {
        start.get(..prefix.len()).is_some_and(|s| s.eq_ignore_ascii_case(prefix.as_bytes()))
    };
    let first = &start[..start.len().min(1024)];
    begins("<!doctype html")
        || begins("<html")
        // Text that only mentions these tags does not begin with one.
        || (begins("<") && (has_tag(first, "<head") || has_tag(first, "<meta")))
}

/// The attributes of a tag, read from after its name up to its closing `>`.
/// Names are in lower case.
fn attributes(mut rest: &str) -> Vec<(String, &str)> {
    let space = |c: char| c.is_ascii_whitespace();
    let mut found = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c| space(c) || c == '/');
        if rest.is_empty() || rest.starts_with(['>', '<']) {
            return found;
        }
        let end = rest.find(|c| space(c) || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len());
        // A stray `=` is taken as a name, so that the scan always moves on.
        let (name, after) = rest.split_at(end.max(1));
        rest = after.trim_start_matches(space);
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start_matches(space);
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    after[1..].split_once(quote).unwrap_or((&after[1..], ""))
                }
                _ => after.split_at(after.find(|c| space(c) || c == '>').unwrap_or(after.len())),
            };
        }
        found.push((name.to_ascii_lowercase(), value));
    }
}

/// The address a page gives for itself. Only absolute http(s) addresses count.
fn page_url(html: &str) -> Option<String> {
    // ASCII lowercasing keeps the byte offsets.
    let lower = html.to_ascii_lowercase();
    let find = |tag: &str, key: &str, wanted: &str, target: &str| {
        lower.match_indices(tag).find_map(|(at, _)| {
            let rest = &html[at + tag.len()..];
            if !rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '/') {
                return None;
            }
            let attributes = attributes(rest);
            let value = |name: &str| attributes.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
            if !value(key)?.split_ascii_whitespace().any(|v| v.eq_ignore_ascii_case(wanted)) {
                return None;
            }
            let url = value(target)?.trim().replace("&amp;", "&");
            is_single_url(&url).then_some(url)
        })
    };
    find("<meta", "property", "og:url", "content")
        .or_else(|| find("<link", "rel", "canonical", "href"))
        .or_else(|| find("<meta", "name", "twitter:url", "content"))
}

/// The page address the sender names, which may list several: the first http(s) one.
/// Read as bytes, since Shortcuts may send raw UTF-8.
fn header_url(headers: &HeaderMap) -> Option<String> {
    let value = std::str::from_utf8(headers.get(PAGE_URL_HEADER)?.as_bytes()).ok()?;
    value.split_whitespace().find(|v| is_single_url(v)).map(str::to_string)
}

/// A shared page stands for its address, which is not fetched; its HTML is never kept.
/// The sender's address wins over the one the page gives.
fn page_link(
    content_type: &str,
    data: &[u8],
    sent: Option<&str>,
) -> Result<Option<Parsed>, Cow<'static, str>> {
    // The address is ASCII, so a page in another encoding gives it too.
    let url = sent.map(str::to_string).or_else(|| page_url(&String::from_utf8_lossy(data)));
    match url {
        Some(url) => Ok(text_content(url.as_bytes())?.map(ready)),
        None => {
            let shown_type = shown_type(content_type);
            let size = data.len();
            eprintln!("popsearch-server: inbox page without an address (type {shown_type}, {size} bytes)");
            Err(NO_PAGE_URL.into())
        }
    }
}

/// The address of the page a Safari web archive holds.
fn archive_url(data: &[u8]) -> Option<String> {
    let archive = plist::Value::from_reader(std::io::Cursor::new(data)).ok()?;
    let main = archive.as_dictionary()?.get("WebMainResource")?.as_dictionary()?;
    let url = main.get("WebResourceURL")?.as_string()?;
    Some(url.to_string())
}

/// A body that is not multipart is the shared item itself, whatever it is called.
fn raw_body(
    name: Option<String>,
    content_type: &str,
    data: &[u8],
    sent_url: Option<&str>,
) -> Result<Option<Parsed>, Cow<'static, str>> {
    let essence = essence_of(content_type);
    let extension = name.as_deref().and_then(plain_extension);
    if essence == "application/x-webarchive" || data.starts_with(b"bplist00") {
        // A shared page means "this page": its address is not fetched.
        return match archive_url(data) {
            Some(url) => Ok(text_content(url.as_bytes())?.map(ready)),
            None => Err(unsupported(content_type, extension.as_deref())),
        };
    }
    if is_html(content_type, data) {
        return page_link(content_type, data, sent_url);
    }
    let untyped = essence.is_empty() || essence == "application/octet-stream";
    let reads_as_text = untyped
        && extension.is_none()
        && sniff(data).is_none()
        && !data.contains(&0)
        && std::str::from_utf8(data).is_ok();
    if essence.starts_with("text/") || reads_as_text {
        let text = std::str::from_utf8(data).map_err(|_| "텍스트를 읽을 수 없습니다.")?;
        return text_or_link(text.trim().as_bytes());
    }
    let name = name.unwrap_or_else(|| default_name(content_type));
    Ok(file_content(name, content_type, data)?.map(ready))
}

/// The picture a Google image result link points at.
fn google_image(link: &str) -> Option<String> {
    let url = url::Url::parse(link).ok()?;
    if !url.host_str()?.contains("google.") || url.path() != "/imgres" {
        return None;
    }
    let (_, target) = url.query_pairs().find(|(key, _)| key == "imgurl")?;
    is_single_url(&target).then(|| target.into_owned())
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let o = ip.octets();
    // IPv4-mapped, NAT64 and 6to4 addresses are judged by the embedded IPv4.
    if s[..6] == [0, 0, 0, 0, 0, 0xffff] || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_public_v4(Ipv4Addr::new(o[12], o[13], o[14], o[15]));
    }
    if s[0] == 0x2002 {
        return is_public_v4(Ipv4Addr::new(o[2], o[3], o[4], o[5]));
    }
    // Global unicast only: not loopback, link-local, unique-local or multicast.
    (s[0] & 0xe000) == 0x2000
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn resolve_public(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let addrs: Vec<SocketAddr> =
        netloc.to_socket_addrs()?.filter(|a| is_public_ip(a.ip())).collect();
    if addrs.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "no public address"));
    }
    Ok(addrs)
}

/// The image name an address ends with, or a default one.
fn url_image_name(url: &str, extension_of_type: &str) -> String {
    let last = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments()?.next_back().map(str::to_string))
        .map(|s| percent_encoding::percent_decode_str(&s).decode_utf8_lossy().into_owned())
        .unwrap_or_default();
    match extension(&last).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" => last,
        _ => format!("공유한 이미지.{extension_of_type}"),
    }
}

/// Blocking. `None` when the address does not give an image of an accepted size.
fn fetch_image(url: &str, allow_private: bool) -> Option<Content> {
    let mut builder = ureq::AgentBuilder::new().timeout(FETCH_TIMEOUT);
    if !allow_private {
        // A proxy would do its own name resolution and bypass the address check.
        builder = builder.try_proxy_from_env(false).resolver(resolve_public);
    }
    let response = builder.build().get(url).set("User-Agent", UA).call().ok()?;
    let content_type = response.header("Content-Type").unwrap_or("").to_string();
    let final_url = response.get_url().to_string();
    let mut data = Vec::new();
    let mut reader = response.into_reader().take(MAX_IMAGE_BYTES as u64 + 1);
    reader.read_to_end(&mut data).ok()?;
    if data.is_empty() || data.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let (media_type, ext) = match sniff(&data) {
        Some((Kind::Image, media_type, ext)) => (media_type.to_string(), ext.to_string()),
        _ => match classify(&content_type, "") {
            Some((Kind::Image, media_type)) => {
                let ext = default_name(&media_type).rsplit_once('.')?.1.to_string();
                (media_type, ext)
            }
            _ => return None,
        },
    };
    let name = url_image_name(&final_url, &ext);
    Some(Content::File { name, media_type, data })
}

/// The image behind a link, or the link itself as text.
async fn follow(link: String, allow_private: bool) -> (Kind, Content) {
    let target = google_image(&link).unwrap_or_else(|| link.clone());
    let image = tokio::task::spawn_blocking(move || fetch_image(&target, allow_private)).await;
    match image.ok().flatten() {
        Some(content) => (Kind::Image, content),
        None => (Kind::Text, Content::Text(link)),
    }
}

async fn parse_multipart(
    request: Request,
    sent_url: Option<&str>,
) -> Result<Vec<Parsed>, Cow<'static, str>> {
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
                file_content(name, &content_type, &data)?.map(ready)
            }
            Some("text") => {
                let content_type = field.content_type().unwrap_or("").to_string();
                let data = field.bytes().await.map_err(|_| BAD_REQUEST)?;
                if is_html(&content_type, &data) {
                    page_link(&content_type, &data, sent_url)?
                } else {
                    text_or_link(&data)?
                }
            }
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

async fn parse(request: Request) -> Result<Vec<Parsed>, Cow<'static, str>> {
    let headers: HeaderMap = request.headers().clone();
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let sent_url = header_url(&headers);
    if essence_of(&content_type) == "multipart/form-data" {
        return parse_multipart(request, sent_url.as_deref()).await;
    }
    let data = Bytes::from_request(request, &()).await.map_err(|_| BAD_REQUEST)?;
    if data.is_empty() {
        return Err(EMPTY.into());
    }
    let name = headers
        .get(FILENAME_HEADER)
        .map(|v| percent_encoding::percent_decode(v.as_bytes()).decode_utf8_lossy().into_owned())
        .filter(|n| !n.is_empty());
    Ok(raw_body(name, &content_type, &data, sent_url.as_deref())?.into_iter().collect())
}

fn failure(message: &str) -> Response {
    let body = json!({ "ok": false, "error": message });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// `POST /api/inbox`. All of a request is stored, or nothing of it.
pub async fn receive(State(app): State<Arc<App>>, request: Request) -> Response {
    let content_type = request.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let content_type = shown_type(content_type.unwrap_or(""));
    let parsed = match parse(request).await {
        Ok(parsed) if parsed.is_empty() => return failure(EMPTY),
        Ok(parsed) => parsed,
        Err(message) => return failure(&message),
    };
    let count = parsed.len();
    let mut items = Vec::with_capacity(count);
    for item in parsed {
        items.push(match item {
            Parsed::Ready(kind, content) => (kind, content),
            Parsed::Link(link) => follow(link, app.inbox.allow_private).await,
        });
    }
    let now = Instant::now();
    for (kind, content) in items {
        let size = match &content {
            Content::File { data, .. } => data.len(),
            Content::Text(text) => text.len(),
        };
        let id = app.inbox.add(content, now);
        eprintln!(
            "popsearch-server: inbox item {id} stored (type {content_type}, {kind:?}, {size} bytes)"
        );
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
        serve_inbox(data, Inbox::default()).await
    }

    async fn serve_inbox(data: &Data, inbox: Inbox) -> (Arc<App>, String) {
        let settings = crate::settings::Store::new(data.0.join("settings.json"));
        let records = data.records();
        let app = Arc::new(App {
            service: crate::service::Service::with_cli(settings.clone(), records.clone(), None),
            records,
            settings,
            auth: None,
            api_key: None,
            tts: None,
            http: reqwest::Client::new(),
            upstream: String::new(),
            static_dir: data.0.clone(),
            update_dir: None,
            inbox,
            mic: Default::default(),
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
            http://10.0.0.1/\r\n\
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
                json!({ "kind": "text", "text": "http://10.0.0.1/" }),
            ]
        );
        let events = app.service.hub.events_after("page", 0);
        assert_eq!(events.len(), 1);
        assert!(events[0].data.contains(r#""event":"inbox""#));
    }

    #[tokio::test]
    async fn mic_signal_needs_the_client_header() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        let url = url.replace("/api/inbox", "/api/mic");
        let request = || reqwest::Client::new().post(&url);
        assert_eq!(send(request()).await.0, 403);
        assert!(!app.mic.take(Instant::now()));

        let (status, reply) = send(request().header(crate::CLIENT_HEADER, "shortcut")).await;
        assert_eq!((status, reply), (200, json!({ "ok": true })));
        assert!(app.mic.take(Instant::now()));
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

    /// A request as the shortcut sends one; `None` sends no content type.
    fn shortcut(url: &str, content_type: Option<&str>) -> reqwest::RequestBuilder {
        let request = reqwest::Client::new().post(url).header(crate::CLIENT_HEADER, "shortcut");
        match content_type {
            Some(content_type) => request.header("content-type", content_type),
            None => request,
        }
    }

    fn taken(app: &App) -> Vec<Value> {
        app.inbox.take(Instant::now()).into_iter().map(to_json).collect()
    }

    #[tokio::test]
    async fn raw_texts() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        for (content_type, body) in [
            (Some("text/plain"), " 첫 줄\n둘째 \n"),
            (None, "타입 없는 글"),
            (Some("application/octet-stream"), "보기 https://example.com/ 끝"),
            (Some("text/uri-list"), "http://192.168.0.1/a.png\r\n"),
        ] {
            let (status, _) = send(shortcut(&url, content_type).body(body)).await;
            assert_eq!(status, 200, "{body}");
        }
        assert_eq!(
            texts(app.inbox.take(Instant::now())),
            [
                "첫 줄\n둘째",
                "타입 없는 글",
                "보기 https://example.com/ 끝",
                "http://192.168.0.1/a.png",
            ]
        );
    }

    /// Serves an image and a page on loopback.
    async fn site() -> String {
        use axum::routing::get;
        let image = || async { ([(header::CONTENT_TYPE, "image/png")], &b"\x89PNG"[..]) };
        let page = || async { ([(header::CONTENT_TYPE, "text/html")], "<html></html>") };
        let router = axum::Router::new()
            .route("/dir/cat.png", get(image))
            .route("/noname", get(image))
            .route("/page", get(page));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        base
    }

    #[tokio::test]
    async fn links_are_followed() {
        let data = Data::new();
        let inbox = Inbox { allow_private: true, ..Inbox::default() };
        let (app, url) = serve_inbox(&data, inbox).await;
        let base = site().await;
        for path in ["/dir/cat.png?w=1", "/noname", "/page", "/missing.png"] {
            let body = format!("{base}{path}\n");
            assert_eq!(send(shortcut(&url, Some("text/plain")).body(body)).await.0, 200);
        }
        let file = |name: &str| {
            json!({ "kind": "file", "name": name, "mediaType": "image/png", "data": "iVBORw==" })
        };
        let text = |path: &str| json!({ "kind": "text", "text": format!("{base}{path}") });
        assert_eq!(
            taken(&app),
            [file("cat.png"), file("공유한 이미지.png"), text("/page"), text("/missing.png")]
        );

        // The multipart text field goes the same way.
        let body = format!(
            "--B\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{base}/noname\r\n--B--\r\n"
        );
        let request = shortcut(&url, Some("multipart/form-data; boundary=B")).body(body);
        assert_eq!(send(request).await.0, 200);
        assert_eq!(taken(&app), [file("공유한 이미지.png")]);
    }

    #[tokio::test]
    async fn links_to_private_addresses_are_not_fetched() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        let link = format!("{}/dir/cat.png", site().await);
        let request = shortcut(&url, Some("text/plain")).body(link.clone());
        assert_eq!(send(request).await.0, 200);
        assert_eq!(texts(app.inbox.take(Instant::now())), [link]);
    }

    #[test]
    fn google_image_links() {
        assert_eq!(
            google_image(
                "https://www.google.co.kr/imgres?q=a&imgurl=https%3A%2F%2Fexample.com%2Fa%2520b.jpg%3Fw%3D1&x=2"
            )
            .as_deref(),
            Some("https://example.com/a%20b.jpg?w=1")
        );
        for other in [
            "https://www.google.com/search?imgurl=https%3A%2F%2Fexample.com%2Fa.jpg",
            "https://example.com/imgres?imgurl=https%3A%2F%2Fexample.com%2Fa.jpg",
            "https://www.google.com/imgres?imgurl=file%3A%2F%2F%2Fetc",
            "https://www.google.com/imgres",
        ] {
            assert_eq!(google_image(other), None, "{other}");
        }
    }

    #[test]
    fn private_addresses_are_refused() {
        for ip in [
            "127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.1.1", "100.64.0.1",
            "0.0.0.0", "::1", "::", "fe80::1", "fc00::1", "fd12::1", "::ffff:192.168.0.1",
            "64:ff9b::a00:1", "2002:c0a8:1::1", "ff02::1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "93.184.216.34", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn html_bodies() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        for (content_type, body) in [
            (
                Some("text/html; charset=utf-8"),
                r#"<link rel="canonical" href="https://example.com/c">
                   <meta property="og:url" content="https://example.com/og">"#,
            ),
            (
                None,
                " \n<!DOCTYPE HTML><html><head><meta property='og:url' content='/relative'>\
                 <LINK href='https://example.com/a?x=1&amp;y=2' REL='canonical'></head></html>",
            ),
            (
                Some("text/plain"),
                "<!-- a > b --><head><meta content=https://example.com/t name=twitter:url>",
            ),
            (Some("text/plain"), "HTML 문서는 <html> 태그로 시작하고 <header>를 씁니다."),
            (Some("text/plain"), "안의 <meta> 태그는 무엇인가요?"),
        ] {
            assert_eq!(send(shortcut(&url, content_type).body(body)).await.0, 200, "{body}");
        }
        assert_eq!(
            texts(app.inbox.take(Instant::now())),
            [
                "https://example.com/og",
                "https://example.com/a?x=1&y=2",
                "https://example.com/t",
                "HTML 문서는 <html> 태그로 시작하고 <header>를 씁니다.",
                "안의 <meta> 태그는 무엇인가요?",
            ]
        );

        // The multipart text field goes the same way.
        let multipart = |html: &str| {
            let body = format!(
                "--B\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{html}\r\n--B--\r\n"
            );
            shortcut(&url, Some("multipart/form-data; boundary=B")).body(body)
        };
        let page = r#"<html><meta property="og:url" content="https://example.com/m"></html>"#;
        assert_eq!(send(multipart(page)).await.0, 200);
        assert_eq!(texts(app.inbox.take(Instant::now())), ["https://example.com/m"]);

        let empty = "<html><head><title>제목</title></head></html>";
        for request in [shortcut(&url, Some("text/html")).body(empty), multipart(empty)] {
            let (status, reply) = send(request).await;
            assert_eq!((status, reply), (400, json!({ "ok": false, "error": NO_PAGE_URL })));
        }
        assert_eq!(app.inbox.count(Instant::now()), 0);
    }

    #[tokio::test]
    async fn web_archives() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        let mut main = plist::Dictionary::new();
        main.insert("WebResourceURL".into(), "https://example.com/page".into());
        let mut root = plist::Dictionary::new();
        root.insert("WebMainResource".into(), plist::Value::Dictionary(main));
        let mut archive = Vec::new();
        plist::Value::Dictionary(root).to_writer_binary(&mut archive).unwrap();

        for content_type in [Some("application/x-webarchive"), Some("application/octet-stream"), None]
        {
            let request = shortcut(&url, content_type).body(archive.clone());
            assert_eq!(send(request).await.0, 200);
        }
        assert_eq!(texts(app.inbox.take(Instant::now())), ["https://example.com/page"; 3]);

        let request = shortcut(&url, Some("application/x-webarchive")).body("bplist00broken");
        let (status, reply) = send(request).await;
        assert_eq!(status, 400);
        assert_eq!(
            reply["error"],
            "지원하지 않는 파일 형식입니다 (application/x-webarchive, 확장자 없음)."
        );
        assert_eq!(app.inbox.count(Instant::now()), 0);
    }

    #[tokio::test]
    async fn page_url_header() {
        let data = Data::new();
        let (app, url) = serve(&data).await;
        let request = |content_type: &str, header: &[u8]| {
            shortcut(&url, Some(content_type)).header(
                PAGE_URL_HEADER,
                reqwest::header::HeaderValue::from_bytes(header).unwrap(),
            )
        };
        let bare = "<!DOCTYPE html><html></html>";
        let titled = r#"<html><meta property="og:url" content="https://og.example/"></html>"#;

        for (body, header, expected) in [
            (bare, "https://example.com/글?a=%20", "https://example.com/글?a=%20"),
            (titled, "https://example.com/", "https://example.com/"),
            (bare, "제목 https://a.example/ https://b.example/", "https://a.example/"),
            (titled, "ftp://example.com/", "https://og.example/"),
        ] {
            let (status, _) = send(request("text/html", header.as_bytes()).body(body)).await;
            assert_eq!(status, 200, "{header}");
            assert_eq!(texts(app.inbox.take(Instant::now())), [expected]);
        }

        let body = format!(
            "--B\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{bare}\r\n--B--\r\n"
        );
        let multipart = request("multipart/form-data; boundary=B", b"https://example.com/");
        assert_eq!(send(multipart.body(body)).await.0, 200);
        assert_eq!(texts(app.inbox.take(Instant::now())), ["https://example.com/"]);

        let image = request("image/png", b"https://example.com/").body("Man");
        assert_eq!(send(image).await.0, 200);
        assert_eq!(
            taken(&app),
            [json!({ "kind": "file", "name": "공유한 이미지.png", "mediaType": "image/png", "data": "TWFu" })]
        );

        for header in [&b"not a url"[..], b"https://example.com/\xff"] {
            let (status, reply) = send(request("text/html", header).body(bare)).await;
            assert_eq!((status, &reply["error"]), (400, &json!(NO_PAGE_URL)));
        }
        assert_eq!(app.inbox.count(Instant::now()), 0);
    }
}
