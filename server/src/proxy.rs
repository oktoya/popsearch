//! Streamed proxy to the Anthropic API with the server's key.

use std::sync::Arc;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::App;

pub const UPSTREAM: &str = "https://api.anthropic.com";
const REQUEST_HEADERS: [&str; 4] = ["content-type", "accept", "anthropic-version", "anthropic-beta"];
const RESPONSE_HEADERS: [&str; 3] = ["content-type", "retry-after", "request-id"];

fn error(status: StatusCode, kind: &str, message: &str) -> Response {
    let body = json!({ "type": "error", "error": { "type": kind, "message": message } });
    (status, Json(body)).into_response()
}

pub async fn messages(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let Ok(body) = body else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "request_too_large", "request body too large");
    };
    forward(&app, Method::POST, "/v1/messages", query, &headers, Some(body)).await
}

pub async fn models(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    forward(&app, Method::GET, "/v1/models", query, &headers, None).await
}

async fn forward(
    app: &App,
    method: Method,
    path: &str,
    query: Option<String>,
    headers: &HeaderMap,
    body: Option<Bytes>,
) -> Response {
    let Some(key) = &app.api_key else {
        return error(StatusCode::UNAUTHORIZED, "authentication_error", "no API key on the server");
    };
    let mut url = format!("{}{path}", app.upstream);
    if let Some(query) = query {
        url.push('?');
        url.push_str(&query);
    }
    let mut request = app.http.request(method, url).header("x-api-key", key);
    for name in REQUEST_HEADERS {
        for value in headers.get_all(name) {
            request = request.header(name, value);
        }
    }
    if let Some(body) = body {
        request = request.body(body);
    }
    let Ok(upstream) = request.send().await else {
        return error(StatusCode::BAD_GATEWAY, "api_error", "cannot reach the Anthropic API");
    };
    let mut response = Response::builder().status(upstream.status());
    for name in RESPONSE_HEADERS {
        if let Some(value) = upstream.headers().get(name) {
            response = response.header(name, value);
        }
    }
    response
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(upstream.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::Request;
    use axum::routing::any;

    /// Echoes what arrived upstream.
    async fn echo(request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let body = axum::body::to_bytes(body, 1024).await.unwrap();
        let headers: std::collections::BTreeMap<_, _> = parts
            .headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
            .collect();
        let seen = json!({
            "uri": parts.uri.to_string(),
            "headers": headers,
            "body": String::from_utf8_lossy(&body),
        });
        let extra = [("request-id", "r1"), ("retry-after", "3"), ("set-cookie", "no=1")];
        (StatusCode::TOO_MANY_REQUESTS, extra, Json(seen)).into_response()
    }

    fn app(upstream: String, api_key: Option<&str>) -> Arc<App> {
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
            api_key: api_key.map(str::to_string),
            tts: None,
            http: reqwest::Client::new(),
            upstream,
            static_dir: dir,
            update_dir: None,
            inbox: Default::default(),
            mic: Default::default(),
            shutdown: tokio::sync::watch::channel(false).1,
            boot: String::new(),
        })
    }

    #[tokio::test]
    async fn forwards_only_listed_headers_and_injects_the_key() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = format!("http://{}", listener.local_addr().unwrap());
        let mock = Router::new().route("/{*path}", any(echo));
        tokio::spawn(axum::serve(listener, mock).into_future());

        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("anthropic-version", "v"),
            ("anthropic-beta", "b"),
            ("content-type", "application/json"),
            ("x-api-key", "server"),
            ("cookie", "c=1"),
            ("x-popsearch-client", "A"),
        ] {
            headers.insert(name, value.parse().unwrap());
        }
        let response = messages(
            State(app(upstream, Some("test-key"))),
            RawQuery(Some("beta=true".to_string())),
            headers,
            Ok(Bytes::from_static(b"{}")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["request-id"], "r1");
        assert_eq!(response.headers()["retry-after"], "3");
        assert!(!response.headers().contains_key("set-cookie"));
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        let seen: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(seen["uri"], "/v1/messages?beta=true");
        assert_eq!(seen["body"], "{}");
        assert_eq!(seen["headers"]["x-api-key"], "test-key");
        assert_eq!(seen["headers"]["anthropic-version"], "v");
        assert_eq!(seen["headers"]["anthropic-beta"], "b");
        assert!(seen["headers"]["cookie"].is_null());
        assert!(seen["headers"]["x-popsearch-client"].is_null());
    }

    #[tokio::test]
    async fn no_key_is_401() {
        let response = models(State(app(String::new(), None)), RawQuery(None), HeaderMap::new()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
