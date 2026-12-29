//! `/api/invoke/<cmd>` and the event stream.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::{self, Stream};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::hub::{Frame, Hub, Record};
use crate::provider_cli::{self, AttachmentInput};
use crate::records::Entry;
use crate::service::Question;
use crate::settings::Settings;
use crate::{App, CLIENT_HEADER, history, inbox, office, og, update};

const CLIENT_ID_LIMIT: usize = 100;

fn valid_client(id: &str) -> Option<&str> {
    Some(id).filter(|id| !id.is_empty() && id.len() <= CLIENT_ID_LIMIT)
}

pub fn client_id(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(CLIENT_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(valid_client)
}

enum Failure {
    Message(String),
    SessionLost,
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure::Message(message)
    }
}

pub fn error_reply(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn args<T: DeserializeOwned>(value: Value) -> Result<T, Failure> {
    serde_json::from_value(value).map_err(|e| Failure::Message(format!("invalid arguments: {e}")))
}

fn reply<T: Serialize>(value: T) -> Result<Value, Failure> {
    serde_json::to_value(value).map_err(|e| Failure::Message(e.to_string()))
}

pub async fn invoke(
    State(app): State<Arc<App>>,
    Path(cmd): Path<String>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let Some(client) = client_id(&headers).map(str::to_string) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Ok(body) = body else {
        return error_reply(StatusCode::BAD_REQUEST, "요청이 너무 크거나 읽을 수 없습니다.");
    };
    let result = tokio::task::spawn_blocking(move || {
        let value = if body.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&body)
                .map_err(|_| Failure::Message("invalid JSON body".to_string()))?
        };
        run(&app, &client, &cmd, value)
    })
    .await;
    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(Failure::Message(message))) => error_reply(StatusCode::BAD_REQUEST, &message),
        Ok(Err(Failure::SessionLost)) => error_reply(StatusCode::CONFLICT, "session-lost"),
        Err(_) => error_reply(StatusCode::BAD_REQUEST, "요청을 처리하지 못했습니다."),
    }
}

#[derive(Deserialize)]
struct SetSettings {
    settings: Settings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryAdd {
    conversation_id: Option<i64>,
    provider: String,
    model: String,
    question: String,
    images: Vec<String>,
    answer: String,
    sources: Option<Vec<history::Source>>,
    web: Option<bool>,
    model_id: Option<String>,
}

#[derive(Deserialize)]
struct HistoryList {
    query: String,
    limit: i64,
}

#[derive(Deserialize)]
struct HistoryId {
    id: i64,
}

#[derive(Deserialize)]
struct HistoryPin {
    id: i64,
    pinned: bool,
}

#[derive(Deserialize)]
struct HistoryReorderPins {
    ids: Vec<i64>,
}

#[derive(Deserialize)]
struct ExtractOffice {
    name: String,
    data: String,
}

#[derive(Deserialize)]
struct PageOgImage {
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ask {
    text: String,
    model: String,
    web_search: bool,
    attachments: Vec<AttachmentInput>,
    #[serde(default)]
    takeover: bool,
    #[serde(default)]
    record: Option<Record>,
}

fn run(app: &App, client: &str, cmd: &str, value: Value) -> Result<Value, Failure> {
    match cmd {
        "get_settings" => reply(app.settings.get()),
        "set_settings" => {
            let a: SetSettings = args(value)?;
            app.settings.set(a.settings)?;
            Ok(Value::Null)
        }
        // The key itself never leaves the server.
        "get_api_key" => reply(app.api_key.as_ref().map(|_| "server")),
        "tts_voices" => reply(app.tts.as_ref().map(|tts| tts.voices()).unwrap_or_default()),
        "get_system_prompt" => reply(provider_cli::SYSTEM_PROMPT),
        "history_add" => {
            let a: HistoryAdd = args(value)?;
            let id = app.records.add(&Entry {
                conversation_id: a.conversation_id,
                provider: &a.provider,
                model: &a.model,
                question: &a.question,
                images: &a.images,
                answer: &a.answer,
                sources: &a.sources.unwrap_or_default(),
                web: a.web.unwrap_or(false),
                model_id: a.model_id.as_deref(),
            })?;
            reply(id)
        }
        "history_list" => {
            let a: HistoryList = args(value)?;
            reply(app.records.list(&a.query, a.limit)?)
        }
        "history_get" => {
            let a: HistoryId = args(value)?;
            reply(app.records.get(a.id)?)
        }
        "history_delete" => {
            let a: HistoryId = args(value)?;
            app.service.hub.delete_conversation(a.id)?;
            Ok(Value::Null)
        }
        "history_pin" => {
            let a: HistoryPin = args(value)?;
            app.records.set_pinned(a.id, a.pinned)?;
            Ok(Value::Null)
        }
        "history_reorder_pins" => {
            let a: HistoryReorderPins = args(value)?;
            app.records.reorder_pins(&a.ids)?;
            Ok(Value::Null)
        }
        "extract_office" => {
            let a: ExtractOffice = args(value)?;
            let bytes = office::decode_base64(&a.data)
                .ok_or_else(|| format!("파일을 읽을 수 없습니다: {}", a.name))?;
            reply(office::extract(&a.name, &bytes)?)
        }
        "page_og_image" => {
            let a: PageOgImage = args(value)?;
            // The server sits inside the home network: public addresses only.
            reply(og::page_image(&a.url, true))
        }
        "new_conversation" => {
            app.service.new_conversation(client);
            Ok(Value::Null)
        }
        "reset_cli_sessions" => {
            app.service.reset_sessions(client);
            Ok(Value::Null)
        }
        "stop_answer" => {
            app.service.stop(client);
            Ok(Value::Null)
        }
        "resume" => reply(app.service.resume(client)),
        "inbox_take" => {
            let items = app.inbox.take(Instant::now());
            Ok(items.into_iter().map(inbox::to_json).collect())
        }
        "mic_take" => Ok(Value::Bool(app.mic.take(Instant::now()))),
        "inbox_count" => Ok(json!({ "count": app.inbox.count(Instant::now()) })),
        "web_update_status" => reply(update::status(app.update_dir.as_deref())),
        "web_update_start" => {
            update::start(app.update_dir.as_deref())?;
            Ok(Value::Null)
        }
        "ask" => {
            let a: Ask = args(value)?;
            let question = Question {
                text: a.text,
                model: a.model,
                web_search: a.web_search,
                attachments: a.attachments,
                record: a.record,
            };
            let reset = app
                .service
                .ask(client, a.takeover, &question)
                .map_err(|_| Failure::SessionLost)?;
            Ok(json!({ "reset": reset }))
        }
        _ => Err(Failure::Message(format!("unknown command: {cmd}"))),
    }
}

struct Events {
    hub: Arc<Hub>,
    client: String,
    hello: Option<String>,
    last: u64,
    pending: VecDeque<Arc<Frame>>,
    signal: watch::Receiver<()>,
    shutdown: watch::Receiver<bool>,
}

impl Drop for Events {
    fn drop(&mut self) {
        self.hub.disconnect(&self.client);
    }
}

async fn next_event(mut s: Events) -> Option<(Result<Event, Infallible>, Events)> {
    if let Some(boot) = s.hello.take() {
        let data = json!({ "event": "hello", "payload": { "boot": boot } }).to_string();
        return Some((Ok(Event::default().data(data)), s));
    }
    loop {
        if *s.shutdown.borrow() {
            return None;
        }
        if let Some(frame) = s.pending.pop_front() {
            s.last = frame.id;
            let event = Event::default().id(frame.id.to_string()).data(&frame.data);
            return Some((Ok(event), s));
        }
        s.pending = s.hub.events_after(&s.client, s.last).into();
        if !s.pending.is_empty() {
            continue;
        }
        tokio::select! {
            changed = s.signal.changed() => changed.ok()?,
            changed = s.shutdown.changed() => changed.ok()?,
        }
    }
}

pub async fn events(
    State(app): State<Arc<App>>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let Some(client) = query.get("client").and_then(|c| valid_client(c)) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    // The header of an automatic reconnect is newer than the URL.
    let last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .or_else(|| query.get("last").and_then(|v| v.parse().ok()))
        .unwrap_or(0);
    let hub = app.service.hub.clone();
    let signal = hub.connect(client);
    let state = Events {
        hub,
        client: client.to_string(),
        hello: Some(app.boot.clone()),
        last,
        pending: VecDeque::new(),
        signal,
        shutdown: app.shutdown.clone(),
    };
    let service = app.service.clone();
    tokio::task::spawn_blocking(move || service.page_opened());
    sse(stream::unfold(state, next_event)).into_response()
}

fn sse<S>(stream: S) -> Sse<axum::response::sse::KeepAliveStream<S>>
where
    S: Stream<Item = Result<Event, Infallible>> + Send + 'static,
{
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
