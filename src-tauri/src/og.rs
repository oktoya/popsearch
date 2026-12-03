use std::io::Read;
use std::time::Duration;

const HEAD_LIMIT: usize = 512 * 1024;
const BODY_LIMIT: u64 = 1024 * 1024;
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(j) = tail.find(';') {
            let ent = &tail[1..j];
            let rep: Option<String> = if ent == "amp" {
                Some("&".into())
            } else if ent == "quot" {
                Some("\"".into())
            } else if ent == "lt" {
                Some("<".into())
            } else if ent == "gt" {
                Some(">".into())
            } else if ent == "apos" {
                Some("'".into())
            } else if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                u32::from_str_radix(h, 16).ok().and_then(char::from_u32).map(|c| c.to_string())
            } else if let Some(d) = ent.strip_prefix('#') {
                d.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
            } else {
                None
            };
            if let Some(r) = rep {
                out.push_str(&r);
                rest = &tail[j + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

// Parses attributes of a tag body (text after "<meta"), returns (name, value) pairs with lowercase names.
fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let b: Vec<char> = tag.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && (b[i].is_whitespace() || b[i] == '/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_whitespace() && b[i] != '=' && b[i] != '/' {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name: String = b[start..i].iter().collect::<String>().to_lowercase();
        while i < b.len() && b[i].is_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == '=' {
            i += 1;
            while i < b.len() && b[i].is_whitespace() {
                i += 1;
            }
            let val: String;
            if i < b.len() && (b[i] == '"' || b[i] == '\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                val = b[vs..i].iter().collect();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_whitespace() {
                    i += 1;
                }
                val = b[vs..i].iter().collect();
            }
            out.push((name, val));
        } else {
            out.push((name, String::new()));
        }
    }
    out
}

pub fn extract_og_image(html: &str, base: &str) -> Option<String> {
    let mut end = html.len().min(HEAD_LIMIT);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let head = &html[..end];
    let lower = head.to_lowercase();
    // Lowercasing may change byte lengths for some chars; only use it if offsets stay aligned.
    let aligned = lower.len() == head.len();
    let mut metas: Vec<(String, String)> = Vec::new(); // (key, content)
    let mut pos = 0;
    while let Some(i) = if aligned { lower[pos..].find("<meta") } else { None } {
        let s = pos + i + 5;
        let e = match lower[s..].find('>') {
            Some(e) => s + e,
            None => break,
        };
        pos = e + 1;
        if !head.is_char_boundary(s) || !head.is_char_boundary(e) {
            continue;
        }
        let attrs = parse_attrs(&head[s..e]);
        let mut key = None;
        let mut content = None;
        for (n, v) in &attrs {
            if (n == "property" || n == "name") && key.is_none() {
                key = Some(v.trim().to_lowercase());
            } else if n == "content" {
                content = Some(v.clone());
            }
        }
        if let (Some(k), Some(c)) = (key, content) {
            let c = decode_entities(c.trim());
            if !c.is_empty() {
                metas.push((k, c));
            }
        }
    }
    let base_url = url::Url::parse(base).ok()?;
    for key in ["og:image", "og:image:url", "og:image:secure_url", "twitter:image", "twitter:image:src"] {
        if let Some((_, c)) = metas.iter().find(|(k, _)| k == key) {
            if let Ok(u) = base_url.join(c) {
                if u.scheme() == "http" || u.scheme() == "https" {
                    return Some(u.to_string());
                }
            }
        }
    }
    None
}

fn fetch_og(url: &str) -> Option<String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(6)).build();
    let resp = agent.get(url).set("User-Agent", UA).call().ok()?;
    let ct = resp.header("Content-Type").unwrap_or("html").to_lowercase();
    if !ct.contains("html") {
        return None;
    }
    let final_url = resp.get_url().to_string();
    let mut buf = Vec::new();
    resp.into_reader().take(BODY_LIMIT).read_to_end(&mut buf).ok()?;
    let body = String::from_utf8_lossy(&buf);
    extract_og_image(&body, &final_url)
}

#[tauri::command]
pub async fn page_og_image(url: String) -> Option<String> {
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || fetch_og(&url)).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: &str = "https://news.example.com/a/b";

    #[test]
    fn property_first() {
        let h = r#"<head><meta property="og:image" content="https://i.example.com/x.jpg"></head>"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://i.example.com/x.jpg"));
    }

    #[test]
    fn content_first() {
        let h = r#"<META content="https://i.example.com/y.jpg" PROPERTY="og:image" />"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://i.example.com/y.jpg"));
    }

    #[test]
    fn single_quotes() {
        let h = "<meta property='og:image' content='https://i.example.com/z.jpg'>";
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://i.example.com/z.jpg"));
    }

    #[test]
    fn amp_entity() {
        let h = r#"<meta property="og:image" content="https://i.example.com/a.jpg?w=1&amp;h=2">"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://i.example.com/a.jpg?w=1&h=2"));
    }

    #[test]
    fn protocol_relative() {
        let h = r#"<meta property="og:image" content="//img.example.com/a.jpg">"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://img.example.com/a.jpg"));
    }

    #[test]
    fn relative_path() {
        let h = r#"<meta property="og:image" content="/a.jpg">"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://news.example.com/a.jpg"));
    }

    #[test]
    fn twitter_fallback() {
        let h = r#"<meta name="twitter:image" content="https://i.example.com/t.jpg">"#;
        assert_eq!(extract_og_image(h, B).as_deref(), Some("https://i.example.com/t.jpg"));
    }

    #[test]
    fn no_tag() {
        assert_eq!(extract_og_image("<html><head><title>x</title></head></html>", B), None);
    }

    #[test]
    fn bad_schemes() {
        let h = r#"<meta property="og:image" content="javascript:alert(1)">"#;
        assert_eq!(extract_og_image(h, B), None);
        let h = r#"<meta property="og:image" content="data:image/png;base64,AAAA">"#;
        assert_eq!(extract_og_image(h, B), None);
    }
}
