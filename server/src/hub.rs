//! Session ownership and the per-client event buffers. No I/O and no CLI here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::history::ConversationDetail;
use crate::records::{Entry, Records};

/// Time after which the buffer of a disconnected client is dropped. Long, because
/// the page has nothing else to end its waiting state when the user comes back.
pub const STALE_LIMIT: Duration = Duration::from_secs(6 * 60 * 60);

const TAKEN_OVER: &str = "다른 창에서 새 질문을 시작해 중단되었습니다.";
const RESUMED_ELSEWHERE: &str = "다른 창에서 이어서 보고 있습니다.";

/// Appended to the saved answer of a turn that was cut off.
pub const CUT_BY_NEW: &str = "\n\n(새 대화를 시작해 중단된 답변입니다)";
pub const CUT_BY_TAKEOVER: &str = "\n\n(다른 창에서 새 질문을 시작해 중단된 답변입니다)";
pub const CUT_BY_SHUTDOWN: &str = "\n\n(서버가 종료되어 중단된 답변입니다)";

/// What the page knows about a turn and the history needs.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub conversation_id: Option<i64>,
    pub question: String,
    pub images: Vec<String>,
    /// The page's `seenCounts` once this turn is done; opaque here.
    pub seen: Map<String, Value>,
}

/// A CLI turn that has not been saved yet. Whoever takes it saves it.
pub struct Turn {
    pub record: Record,
    pub model: String,
    pub web: bool,
    /// The answer so far.
    pub text: String,
}

/// The conversation the CLI sessions hold.
struct Held {
    conversation_id: i64,
    seen: Map<String, Value>,
}

#[derive(Serialize, Debug)]
pub struct Running {
    pub question: String,
    pub images: Vec<String>,
    pub model: String,
    pub web: bool,
}

/// Reply of `resume`.
#[derive(Serialize, Debug)]
pub struct Resumed {
    pub conversation: Option<ConversationDetail>,
    pub seen: Map<String, Value>,
    pub running: Option<Running>,
}

#[derive(Debug)]
pub struct Frame {
    pub id: u64,
    pub data: String,
}

struct Client {
    buffer: Vec<Arc<Frame>>,
    signal: watch::Sender<()>,
    connections: usize,
    seen: Instant,
}

impl Client {
    fn new() -> Client {
        Client {
            buffer: Vec::new(),
            signal: watch::Sender::new(()),
            connections: 0,
            seen: Instant::now(),
        }
    }
}

struct State {
    owner: Option<String>,
    in_flight: bool,
    /// CLI sessions have been started and not stopped since.
    sessions: bool,
    closing: bool,
    last_activity: Instant,
    last_id: u64,
    clients: HashMap<String, Client>,
    turn: Option<Turn>,
    held: Option<Held>,
}

impl State {
    fn push(&mut self, client: &str, event: &str, payload: serde_json::Value) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.last_id = now_ms.max(self.last_id + 1);
        let frame = Frame {
            id: self.last_id,
            data: serde_json::json!({ "event": event, "payload": payload }).to_string(),
        };
        let client = self.clients.entry(client.to_string()).or_insert_with(Client::new);
        client.buffer.push(Arc::new(frame));
        client.signal.send_replace(());
    }

    /// Saves the running turn, if any, with what has arrived of it.
    fn cut_off(&mut self, records: &Records, note: &str) {
        if let Some(mut turn) = self.turn.take() {
            turn.text.push_str(note);
            save(records, &turn, None);
        }
        self.in_flight = false;
    }
}

fn save(records: &Records, turn: &Turn, model_id: Option<&str>) -> Option<i64> {
    let saved = records.add(&Entry {
        conversation_id: turn.record.conversation_id,
        provider: "cli",
        model: &turn.model,
        question: &turn.record.question,
        images: &turn.record.images,
        answer: &turn.text,
        sources: &[],
        web: turn.web,
        model_id,
    });
    if saved.is_err() {
        eprintln!("popsearch-server: cannot save a turn to the history");
    }
    saved.ok()
}

pub struct Hub {
    state: Mutex<State>,
    records: Arc<Records>,
}

impl Hub {
    pub fn new(records: Arc<Records>) -> Hub {
        Hub {
            records,
            state: Mutex::new(State {
                owner: None,
                in_flight: false,
                sessions: false,
                closing: false,
                last_activity: Instant::now(),
                last_id: 0,
                clients: HashMap::new(),
                turn: None,
                held: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An event of the CLI sessions: goes to the owner. Never blocks on a client.
    /// A finished turn is saved before the page hears of it.
    pub fn emit(&self, event: &str, mut payload: serde_json::Value) {
        let mut s = self.lock();
        let Some(owner) = s.owner.clone() else {
            return;
        };
        // Late events of a turn that has already ended must not reach a page.
        if !s.in_flight {
            return;
        }
        match event {
            "popsearch://chunk" => {
                if let (Some(turn), Some(text)) = (s.turn.as_mut(), payload["text"].as_str()) {
                    turn.text.push_str(text);
                }
            }
            "popsearch://done" => {
                s.in_flight = false;
                if let Some(turn) = s.turn.take()
                    && let Some(id) = save(&self.records, &turn, payload["model"].as_str())
                {
                    payload["conversationId"] = id.into();
                    s.held = Some(Held {
                        conversation_id: id,
                        seen: turn.record.seen,
                    });
                }
                // The session that held the conversation is gone.
                if payload["sessionLost"] == true {
                    s.held = None;
                }
            }
            "popsearch://error" => {
                // The shutdown saves the running turn.
                if s.closing {
                    return;
                }
                s.in_flight = false;
                s.turn = None;
            }
            _ => {}
        }
        s.push(&owner, event, payload);
    }

    /// An event for every page, whoever owns the sessions.
    pub fn broadcast(&self, event: &str, payload: serde_json::Value) {
        let mut s = self.lock();
        let clients: Vec<String> = s.clients.keys().cloned().collect();
        for client in clients {
            s.push(&client, event, payload.clone());
        }
    }

    /// The running turn is being stopped: save what has arrived of it.
    pub fn cut_off(&self, note: &str) {
        self.lock().cut_off(&self.records, note);
    }

    /// Hands the current conversation, or the running answer, to a new page.
    pub fn resume(&self, client: &str) -> Option<Resumed> {
        let mut s = self.lock();
        if let Some(turn) = &s.turn {
            let running = Running {
                question: turn.record.question.clone(),
                images: turn.record.images.clone(),
                model: turn.model.clone(),
                web: turn.web,
            };
            let id = turn.record.conversation_id;
            let conversation = id.and_then(|id| self.records.get(id).ok());
            let seen = match &s.held {
                Some(held) if id == Some(held.conversation_id) => held.seen.clone(),
                _ => Map::new(),
            };
            if let Some(previous) = s.owner.replace(client.to_string()).filter(|p| p != client) {
                let buffer = s
                    .clients
                    .get_mut(&previous)
                    .map(|c| std::mem::take(&mut c.buffer))
                    .unwrap_or_default();
                let entry = s.clients.entry(client.to_string()).or_insert_with(Client::new);
                entry.buffer = buffer;
                entry.seen = Instant::now();
                entry.signal.send_replace(());
                let message = serde_json::json!({ "message": RESUMED_ELSEWHERE });
                s.push(&previous, "popsearch://error", message);
            }
            return Some(Resumed {
                conversation,
                seen,
                running: Some(running),
            });
        }
        let conversation = self.records.current()?;
        let seen = match &s.held {
            Some(held) if held.conversation_id == conversation.id && !s.in_flight => {
                let seen = held.seen.clone();
                s.owner = Some(client.to_string());
                seen
            }
            _ => Map::new(),
        };
        Some(Resumed {
            conversation: Some(conversation),
            seen,
            running: None,
        })
    }

    /// Deletes from the history; nothing may keep referring to the id, which
    /// SQLite can give to a later conversation.
    pub fn delete_conversation(&self, id: i64) -> Result<(), String> {
        let mut s = self.lock();
        self.records.delete(id)?;
        if s.held.as_ref().is_some_and(|h| h.conversation_id == id) {
            s.held = None;
        }
        if let Some(turn) = s.turn.as_mut()
            && turn.record.conversation_id == Some(id)
        {
            turn.record.conversation_id = None;
        }
        Ok(())
    }

    pub fn in_flight(&self) -> bool {
        self.lock().in_flight
    }

    pub fn owner(&self) -> Option<String> {
        self.lock().owner.clone()
    }

    pub fn clear_current(&self) {
        self.records.clear_current();
    }

    /// Makes `client` the owner; a previous owner with an answer in flight is told.
    pub fn take_over(&self, client: &str) {
        let mut s = self.lock();
        let previous = s.owner.replace(client.to_string());
        if let Some(previous) = previous.filter(|p| p != client) {
            if s.in_flight {
                s.push(&previous, "popsearch://error", serde_json::json!({ "message": TAKEN_OVER }));
            }
        }
        s.cut_off(&self.records, CUT_BY_TAKEOVER);
        s.held = None;
    }

    /// The owner is about to ask: clear its buffer and mark the answer in flight.
    pub fn begin_turn(&self, client: &str, turn: Option<Turn>) {
        let mut s = self.lock();
        s.turn = turn;
        let entry = s.clients.entry(client.to_string()).or_insert_with(Client::new);
        entry.buffer.clear();
        entry.seen = Instant::now();
        s.in_flight = true;
        s.sessions = true;
        s.last_activity = Instant::now();
    }

    /// The sessions were (re)started without a question.
    pub fn sessions_started(&self) {
        let mut s = self.lock();
        s.in_flight = false;
        s.turn = None;
        s.held = None;
        s.sessions = true;
        s.last_activity = Instant::now();
    }

    pub fn sessions_stopped(&self) {
        let mut s = self.lock();
        s.in_flight = false;
        s.turn = None;
        s.held = None;
        s.sessions = false;
    }

    pub fn has_sessions(&self) -> bool {
        self.lock().sessions
    }

    pub fn close(&self) {
        self.lock().closing = true;
    }

    pub fn is_closing(&self) -> bool {
        self.lock().closing
    }

    /// True (and the owner is cleared) when the sessions should be stopped.
    pub fn expire_idle(&self, now: Instant, limit: Duration) -> bool {
        let mut s = self.lock();
        let idle = (s.sessions || s.owner.is_some())
            && !s.in_flight
            && now.saturating_duration_since(s.last_activity) >= limit;
        if idle {
            s.owner = None;
            s.held = None;
            s.sessions = false;
        }
        idle
    }

    pub fn drop_stale(&self, now: Instant) {
        let mut s = self.lock();
        let busy = if s.in_flight { s.owner.clone() } else { None };
        s.clients.retain(|id, c| {
            c.connections > 0
                || busy.as_ref() == Some(id)
                || now.saturating_duration_since(c.seen) < STALE_LIMIT
        });
    }

    pub fn connect(&self, client: &str) -> watch::Receiver<()> {
        let mut s = self.lock();
        let entry = s.clients.entry(client.to_string()).or_insert_with(Client::new);
        entry.connections += 1;
        entry.signal.subscribe()
    }

    pub fn disconnect(&self, client: &str) {
        let mut s = self.lock();
        if let Some(c) = s.clients.get_mut(client) {
            c.connections = c.connections.saturating_sub(1);
            c.seen = Instant::now();
        }
    }

    pub fn events_after(&self, client: &str, last: u64) -> Vec<Arc<Frame>> {
        let s = self.lock();
        s.clients
            .get(client)
            .map(|c| c.buffer.iter().filter(|f| f.id > last).cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::testing::Data;

    const LIMIT: Duration = Duration::from_secs(10 * 60);

    fn hub() -> (Hub, Data) {
        let data = Data::new();
        (Hub::new(data.records()), data)
    }

    fn chunk(hub: &Hub, text: &str) {
        hub.emit("popsearch://chunk", serde_json::json!({ "text": text }));
    }

    #[test]
    fn replay_after_id() {
        let (hub, _data) = hub();
        hub.take_over("a");
        hub.begin_turn("a", None);
        chunk(&hub, "1");
        chunk(&hub, "2");
        chunk(&hub, "3");
        let all = hub.events_after("a", 0);
        assert_eq!(all.len(), 3);
        assert!(all.windows(2).all(|w| w[0].id < w[1].id));
        let rest = hub.events_after("a", all[0].id);
        assert_eq!(rest.len(), 2);
        assert!(rest[0].data.contains(r#""text":"2""#));
        assert!(hub.events_after("a", all[2].id).is_empty());
        assert!(hub.events_after("b", 0).is_empty());

        hub.begin_turn("a", None);
        assert!(hub.events_after("a", 0).is_empty());
        chunk(&hub, "4");
        assert!(hub.events_after("a", 0)[0].id > all[2].id);
    }

    #[test]
    fn idle_expiry() {
        let (hub, _data) = hub();
        let later = || Instant::now() + LIMIT;
        assert!(!hub.expire_idle(later(), LIMIT));
        hub.take_over("a");
        hub.begin_turn("a", None);
        assert!(!hub.expire_idle(later(), LIMIT));
        hub.emit("popsearch://done", serde_json::json!({}));
        assert!(!hub.expire_idle(Instant::now(), LIMIT));
        assert!(hub.expire_idle(later(), LIMIT));
        assert_eq!(hub.owner(), None);
        assert!(!hub.has_sessions());
    }

    #[test]
    fn stale_buffers_are_dropped() {
        let (hub, _data) = hub();
        let later = || Instant::now() + STALE_LIMIT;
        hub.take_over("a");
        hub.begin_turn("a", None);
        chunk(&hub, "1");
        hub.connect("b");
        // The owner's answer is in flight and "b" is connected.
        hub.drop_stale(later());
        assert_eq!(hub.events_after("a", 0).len(), 1);
        hub.emit("popsearch://done", serde_json::json!({}));
        hub.drop_stale(Instant::now());
        assert_eq!(hub.events_after("a", 0).len(), 2);
        // Still there when the user returns hours later.
        hub.drop_stale(Instant::now() + Duration::from_secs(5 * 60 * 60));
        assert_eq!(hub.events_after("a", 0).len(), 2);
        hub.drop_stale(later());
        assert!(hub.events_after("a", 0).is_empty());
        assert_eq!(hub.lock().clients.len(), 1);
    }
}
