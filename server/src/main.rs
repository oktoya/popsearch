//! PopSearch web server: the desktop frontend's commands over HTTP and SSE.

#[allow(dead_code)]
#[path = "../../src-tauri/src/history.rs"]
mod history;
#[allow(dead_code)]
#[path = "../../src-tauri/src/office.rs"]
mod office;
#[allow(dead_code)]
#[path = "../../src-tauri/src/og.rs"]
mod og;
#[allow(dead_code)]
#[path = "../../src-tauri/src/provider_cli.rs"]
mod provider_cli;

mod api;
mod auth;
mod hub;
mod inbox;
mod mic;
mod proxy;
mod records;
mod service;
mod settings;
mod statics;
mod tts;
mod update;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use tokio::sync::watch;

const BODY_LIMIT: usize = 50 * 1024 * 1024;
pub const CLIENT_HEADER: &str = "x-popsearch-client";

pub struct App {
    pub service: Arc<service::Service>,
    pub records: Arc<records::Records>,
    pub settings: settings::Store,
    pub auth: Option<auth::Access>,
    pub api_key: Option<String>,
    /// The cloud voice; `None` without its key.
    pub tts: Option<tts::Tts>,
    pub http: reqwest::Client,
    /// Base URL of the Anthropic API (replaced only by tests).
    pub upstream: String,
    pub static_dir: PathBuf,
    /// Folder shared with the updater container; `None` disables the update button.
    pub update_dir: Option<PathBuf>,
    /// Shared files and texts waiting for a page.
    pub inbox: inbox::Inbox,
    /// The shortcut's request to turn the mic on.
    pub mic: mic::Mic,
    /// Set to true once, when the server is shutting down.
    pub shutdown: watch::Receiver<bool>,
    /// Random per server start.
    pub boot: String,
}

struct Config {
    listen: String,
    data: PathBuf,
    static_dir: PathBuf,
    api_key: Option<String>,
    tts: Option<tts::Tts>,
    access: Option<(String, String)>,
    idle_limit: Option<Duration>,
    update_dir: Option<PathBuf>,
}

fn env_value(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// `POPSEARCH_CLI_IDLE_MINUTES`: unset or 0 means the CLI is never stopped for idleness.
fn parse_idle_minutes(value: Option<&str>) -> Result<Option<Duration>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let seconds = value.parse::<u64>().ok().and_then(|m| m.checked_mul(60));
    match seconds {
        Some(0) => Ok(None),
        Some(seconds) => Ok(Some(Duration::from_secs(seconds))),
        None => Err(format!(
            "POPSEARCH_CLI_IDLE_MINUTES must be a non-negative integer, got {value:?}."
        )),
    }
}

/// Set but empty, as compose passes a variable that `.env` leaves blank.
fn is_set_but_empty(value: Option<std::ffi::OsString>) -> bool {
    value.is_some_and(|v| v.is_empty())
}

fn read_config() -> Result<Config, String> {
    let access = match (env_value("CF_ACCESS_TEAM_DOMAIN"), env_value("CF_ACCESS_AUD")) {
        (Some(team), Some(aud)) => Some((team, aud)),
        _ if env_value("POPSEARCH_INSECURE_NO_AUTH").as_deref() == Some("1") => None,
        _ => {
            return Err("CF_ACCESS_TEAM_DOMAIN and CF_ACCESS_AUD must both be set \
                        (or POPSEARCH_INSECURE_NO_AUTH=1 to run without authentication)."
                .to_string());
        }
    };
    Ok(Config {
        listen: env_value("POPSEARCH_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".to_string()),
        data: env_value("POPSEARCH_DATA").unwrap_or_else(|| "/data".to_string()).into(),
        static_dir: env_value("POPSEARCH_STATIC").unwrap_or_else(|| "/app/web".to_string()).into(),
        api_key: env_value("POPSEARCH_API_KEY"),
        tts: tts::Tts::from_values(
            env_value("POPSEARCH_AZURE_SPEECH_KEY"),
            env_value("POPSEARCH_AZURE_SPEECH_REGION"),
            env_value("POPSEARCH_GOOGLE_TTS_KEY"),
            env_value("POPSEARCH_GOOGLE_TTS_REGION"),
        )?,
        access,
        idle_limit: parse_idle_minutes(env_value("POPSEARCH_CLI_IDLE_MINUTES").as_deref())?,
        update_dir: env_value("POPSEARCH_UPDATE_DIR").map(PathBuf::from),
    })
}

fn main() {
    let config = read_config();
    // SAFETY: no other thread exists yet. The `claude` child processes must not
    // inherit any key.
    unsafe {
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("POPSEARCH_API_KEY");
        std::env::remove_var("POPSEARCH_AZURE_SPEECH_KEY");
        std::env::remove_var("POPSEARCH_GOOGLE_TTS_KEY");
        if is_set_but_empty(std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN")) {
            std::env::remove_var("CLAUDE_CODE_OAUTH_TOKEN");
        }
    }
    let result = config.and_then(|config| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let result = runtime.block_on(run(config));
        runtime.shutdown_timeout(Duration::from_secs(1));
        result
    });
    if let Err(message) = result {
        eprintln!("popsearch-server: {message}");
        std::process::exit(1);
    }
}

/// The client that everything but Google's voices shares.
fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        // `http2` is compiled in for Google's voices only.
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        // The connection opened ahead for the cloud voice must still be there.
        .pool_idle_timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

async fn run(config: Config) -> Result<(), String> {
    let history = history::open_at(&config.data.join("history.db"))
        .map_err(|e| format!("cannot open the history database: {e}"))?;
    let records = Arc::new(records::Records::new(history, &config.data));
    let settings = settings::Store::new(config.data.join("settings.json"));
    let http = http_client().map_err(|e| e.to_string())?;
    let auth = config
        .access
        .map(|(team, aud)| auth::Access::new(team, aud, http.clone()));
    if auth.is_none() {
        eprintln!("popsearch-server: WARNING: authentication is disabled");
    }
    let service = service::Service::with_cli(settings.clone(), records.clone(), config.idle_limit);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = Arc::new(App {
        service: service.clone(),
        records,
        settings,
        auth,
        api_key: config.api_key,
        tts: config.tts,
        http,
        upstream: proxy::UPSTREAM.to_string(),
        static_dir: config.static_dir,
        update_dir: config.update_dir,
        inbox: inbox::Inbox::default(),
        mic: mic::Mic::default(),
        shutdown: shutdown_rx.clone(),
        boot: boot_id(),
    });

    let listener = tokio::net::TcpListener::bind(&config.listen)
        .await
        .map_err(|e| format!("cannot listen on {}: {e}", config.listen))?;
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| e.to_string())?;
    eprintln!("popsearch-server: listening on {}", config.listen);

    // Kept running: start the CLI now, so the first question after a restart is fast too.
    // Does nothing for the API provider; a missing `claude` is reported on the first ask.
    if config.idle_limit.is_none() {
        let starter = service.clone();
        tokio::task::spawn_blocking(move || starter.page_opened());
    }

    let reaper = service.clone();
    let sweeper = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        loop {
            tick.tick().await;
            sweeper.inbox.purge(std::time::Instant::now());
            let service = reaper.clone();
            let _ = tokio::task::spawn_blocking(move || service.reap(std::time::Instant::now())).await;
        }
    });

    let mut stop = shutdown_rx;
    let server = tokio::spawn(
        axum::serve(listener, router(app))
            .with_graceful_shutdown(async move {
                let _ = stop.wait_for(|stop| *stop).await;
            })
            .into_future(),
    );

    #[cfg(unix)]
    tokio::select! {
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    let _ = shutdown_tx.send(true);
    let cleanup = async {
        let _ = tokio::task::spawn_blocking(move || service.shutdown()).await;
        // Requests still running (e.g. a proxied stream) are cut off by the timeout.
        let _ = server.await;
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), cleanup).await;
    Ok(())
}

fn boot_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded from the OS random source.
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    format!("{:016x}", hasher.finish())
}

fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/api/invoke/{cmd}", post(api::invoke))
        .route("/api/anthropic/v1/messages", post(proxy::messages))
        .route("/api/anthropic/v1/models", get(proxy::models))
        .route("/api/anthropic/{*rest}", any(not_found))
        .route("/api/inbox", post(inbox::receive))
        .route("/api/mic", post(mic::receive))
        .route("/api/tts", post(tts::speak))
        .route("/api/tts/warm", post(tts::warm))
        .route("/api/{*rest}", any(not_found))
        .route_layer(middleware::from_fn(require_client))
        .route("/api/events", get(api::events));

    Router::new()
        .merge(api)
        .fallback(statics::serve)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(app.clone(), require_access))
        .route("/healthz", get(|| async { "ok" }))
        .layer(middleware::from_fn(response_headers))
        .with_state(app)
}

async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// Custom header: a cross-site page cannot send it without CORS, which is never allowed.
async fn require_client(request: Request, next: Next) -> Response {
    if api::client_id(request.headers()).is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

async fn require_access(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    if let Some(access) = &app.auth {
        let token = request
            .headers()
            .get("cf-access-jwt-assertion")
            .and_then(|v| v.to_str().ok());
        let allowed = match token {
            Some(token) => access.verify(token).await,
            None => false,
        };
        if !allowed {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(request).await
}

async fn response_headers(request: Request, next: Next) -> Response {
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if is_api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    let is_sse = headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
    if is_sse {
        headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_minutes() {
        assert_eq!(parse_idle_minutes(None), Ok(None));
        assert_eq!(parse_idle_minutes(Some("0")), Ok(None));
        assert_eq!(parse_idle_minutes(Some("15")), Ok(Some(Duration::from_secs(900))));
        for bad in ["abc", "-1", "1.5", "10m", "18446744073709551615"] {
            assert!(parse_idle_minutes(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn empty_token_is_removed() {
        assert!(is_set_but_empty(Some("".into())));
        assert!(!is_set_but_empty(Some("token".into())));
        assert!(!is_set_but_empty(None));
    }
}
