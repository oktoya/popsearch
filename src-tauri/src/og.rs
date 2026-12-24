use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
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

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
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
    // IPv4-mapped and NAT64 (64:ff9b::/96) addresses are judged by the embedded IPv4.
    if s[..6] == [0, 0, 0, 0, 0, 0xffff] || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        let o = ip.octets();
        return is_public_v4(Ipv4Addr::new(o[12], o[13], o[14], o[15]));
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80)
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn resolve_public(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let addrs: Vec<SocketAddr> = netloc.to_socket_addrs()?.filter(|a| is_public_ip(a.ip())).collect();
    if addrs.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "no public address"));
    }
    Ok(addrs)
}

fn fetch_og(url: &str, block_private: bool) -> Option<String> {
    let mut builder = ureq::AgentBuilder::new().timeout(Duration::from_secs(6));
    if block_private {
        // A proxy would do its own name resolution and bypass the address check.
        builder = builder.try_proxy_from_env(false).resolver(resolve_public);
    }
    let agent = builder.build();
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

/// Blocking. With `block_private`, only public addresses are contacted (redirects included).
pub fn page_image(url: &str, block_private: bool) -> Option<String> {
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    fetch_og(url, block_private)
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

    #[test]
    fn public_addresses() {
        for ip in [
            "8.8.8.8", "1.1.1.1", "100.63.255.255", "100.128.0.0", "172.32.0.1", "192.0.1.1",
            "198.17.255.255", "198.20.0.0", "223.255.255.255", "2606:4700:4700::1111",
            "::ffff:8.8.8.8", "64:ff9b::808:808",
        ] {
            assert!(is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn non_public_addresses() {
        for ip in [
            "127.0.0.1", "127.255.255.254", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1",
            "169.254.169.254", "0.0.0.0", "0.1.2.3", "255.255.255.255", "224.0.0.1", "100.64.0.0",
            "100.127.255.255", "192.0.0.8", "198.18.0.1", "198.19.255.255", "240.0.0.1", "::1", "::",
            "fc00::1", "fdff::1", "fe80::1", "febf::1", "ff02::1", "::ffff:127.0.0.1",
            "::ffff:192.168.0.1", "64:ff9b::a00:1", "64:ff9b::7f00:1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn blocked_resolution() {
        assert!(resolve_public("127.0.0.1:80").is_err());
        assert!(resolve_public("[::1]:80").is_err());
        assert!(resolve_public("8.8.8.8:80").is_ok());
        assert_eq!(page_image("http://127.0.0.1:1/", true), None);
        assert_eq!(page_image("file:///etc/passwd", false), None);
    }
}
