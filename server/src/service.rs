//! Ownership rules of the single CLI session set. All methods block.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::hub::{CUT_BY_NEW, CUT_BY_SHUTDOWN, Hub, Record, Resumed, Turn};
use crate::provider_cli::{self, AttachmentInput};
use crate::records::Records;
use crate::settings::Store;

/// The CLI sessions, separated so that tests never start `claude`.
pub trait Cli: Send + Sync {
    fn ask(&self, model: &str, web: bool, text: &str, attachments: &[AttachmentInput]);
    fn stop(&self);
    fn new_conversation(&self);
    fn reset_sessions(&self);
    fn warm_up(&self);
    fn kill_all(&self);
}

#[derive(Clone)]
struct ServerHost {
    hub: Arc<Hub>,
    settings: Store,
}

impl provider_cli::Host for ServerHost {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        self.hub.emit(event, payload);
    }

    fn web_search(&self) -> bool {
        self.settings.get().web_search
    }

    fn default_model(&self) -> String {
        self.settings.get().default_model
    }
}

/// What to answer while `claude` is missing, from the state word `start.sh` wrote.
fn missing_claude_message(state: &str) -> Option<&'static str> {
    match state.trim() {
        "downloading" => Some(
            "Claude Code를 내려받는 중입니다. 처음 한 번만 받으며 몇 분 걸릴 수 있습니다. 잠시 뒤 다시 물어보세요.",
        ),
        "no-token" => Some(
            "CLI(구독) 방식을 쓰려면 NAS의 .env에 CLAUDE_CODE_OAUTH_TOKEN을 넣고 sudo docker compose up -d를 실행하세요.",
        ),
        "cannot-run" => Some(
            "이 서버의 CPU에서는 Claude Code가 실행되지 않습니다. 설정에서 API 방식을 고르세요.",
        ),
        "failed" => Some(
            "Claude Code를 설치하지 못했습니다. NAS에서 sudo docker compose logs popsearch를 실행해 claude-code:로 시작하는 줄을 확인하세요.",
        ),
        _ => None,
    }
}

fn claude_state_message() -> Option<&'static str> {
    let dir = std::path::PathBuf::from(std::env::var_os("POPSEARCH_CLAUDE_DIR")?);
    missing_claude_message(&std::fs::read_to_string(dir.join("state")).ok()?)
}

struct RealCli {
    manager: provider_cli::Manager,
    host: ServerHost,
}

impl Cli for RealCli {
    fn ask(&self, model: &str, web: bool, text: &str, attachments: &[AttachmentInput]) {
        if provider_cli::find_claude_bin().is_none()
            && let Some(message) = claude_state_message()
        {
            let payload = serde_json::json!({ "message": message });
            self.host.hub.emit("popsearch://error", payload);
            return;
        }
        self.manager.ask(&self.host, model, web, text, attachments);
    }

    fn stop(&self) {
        self.manager.stop(&self.host);
    }

    fn new_conversation(&self) {
        self.manager.new_conversation(&self.host);
    }

    fn reset_sessions(&self) {
        self.manager.reset_sessions(&self.host);
    }

    fn warm_up(&self) {
        self.manager.warm_up(&self.host);
    }

    fn kill_all(&self) {
        self.manager.kill_all();
    }
}

#[derive(Debug, PartialEq)]
pub struct SessionLost;

pub struct Question {
    pub text: String,
    pub model: String,
    pub web_search: bool,
    pub attachments: Vec<AttachmentInput>,
    /// Without it the server does not save the turn.
    pub record: Option<Record>,
}

pub struct Service {
    pub hub: Arc<Hub>,
    cli: Box<dyn Cli>,
    settings: Store,
    /// Stop the CLI after this long without use; `None` keeps it running.
    idle_limit: Option<Duration>,
    /// Held over every ownership decision together with the CLI call that follows it.
    ops: Mutex<()>,
}

impl Service {
    pub fn with_cli(
        settings: Store,
        records: Arc<Records>,
        idle_limit: Option<Duration>,
    ) -> Arc<Service> {
        let hub = Arc::new(Hub::new(records));
        let cli = RealCli {
            manager: provider_cli::Manager::new(),
            host: ServerHost {
                hub: hub.clone(),
                settings: settings.clone(),
            },
        };
        Arc::new(Service::new(hub, Box::new(cli), settings, idle_limit))
    }

    pub fn new(
        hub: Arc<Hub>,
        cli: Box<dyn Cli>,
        settings: Store,
        idle_limit: Option<Duration>,
    ) -> Service {
        Service {
            hub,
            cli,
            settings,
            idle_limit,
            ops: Mutex::new(()),
        }
    }

    fn op(&self) -> MutexGuard<'_, ()> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn uses_cli(&self) -> bool {
        self.settings.get().provider == "cli"
    }

    fn is_owner(&self, client: &str) -> bool {
        self.hub.owner().as_deref() == Some(client)
    }

    /// Returns true when the caller took the sessions over (a new conversation).
    pub fn ask(&self, client: &str, takeover: bool, q: &Question) -> Result<bool, SessionLost> {
        let _op = self.op();
        if self.hub.is_closing() {
            return Err(SessionLost);
        }
        let reset = !self.is_owner(client);
        if reset {
            if !takeover {
                return Err(SessionLost);
            }
            // The old sessions are killed first so that they cannot write to the new owner.
            self.cli.new_conversation();
            self.hub.take_over(client);
        }
        let turn = q.record.clone().map(|mut record| {
            if reset {
                // The other contexts did not survive the takeover.
                let key = if q.web_search {
                    format!("{}:web", q.model)
                } else {
                    q.model.clone()
                };
                record.seen.retain(|k, _| *k == key);
            }
            Turn {
                record,
                model: q.model.clone(),
                web: q.web_search,
                text: String::new(),
            }
        });
        self.hub.begin_turn(client, turn);
        self.cli.ask(&q.model, q.web_search, &q.text, &q.attachments);
        Ok(reset)
    }

    /// Stops the answer in flight, only for the page that owns it.
    pub fn stop(&self, client: &str) {
        let _op = self.op();
        if self.is_owner(client) && self.hub.in_flight() {
            self.cli.stop();
        }
    }

    pub fn new_conversation(&self, client: &str) {
        let _op = self.op();
        if self.hub.is_closing() {
            return;
        }
        let owner = self.is_owner(client);
        if owner {
            // Saved first: saving makes it the current conversation again.
            self.hub.cut_off(CUT_BY_NEW);
        }
        // From any page: a new page must not show the old conversation.
        self.hub.clear_current();
        if !owner {
            return;
        }
        if self.uses_cli() {
            self.cli.new_conversation();
            self.hub.sessions_started();
        } else {
            self.cli.kill_all();
            self.hub.sessions_stopped();
        }
    }

    pub fn reset_sessions(&self, client: &str) {
        let _op = self.op();
        if self.hub.is_closing() || self.hub.owner().is_some_and(|o| o != client) {
            return;
        }
        // Stopping the sessions ends an answer in progress.
        self.hub.cut_off(CUT_BY_NEW);
        if self.uses_cli() {
            self.cli.reset_sessions();
            self.hub.sessions_started();
        } else {
            self.cli.kill_all();
            self.hub.sessions_stopped();
        }
    }

    /// A page was loaded: what it should show, if anything.
    pub fn resume(&self, client: &str) -> Option<Resumed> {
        let _op = self.op();
        if self.hub.is_closing() {
            return None;
        }
        self.hub.resume(client)
    }

    /// A page opened its event stream, or the server started with no idle limit:
    /// warm the sessions up if there are none.
    pub fn page_opened(&self) {
        let _op = self.op();
        if self.hub.is_closing() || self.hub.has_sessions() || !self.uses_cli() {
            return;
        }
        self.cli.warm_up();
        self.hub.sessions_started();
    }

    pub fn reap(&self, now: Instant) {
        let _op = self.op();
        if let Some(limit) = self.idle_limit
            && self.hub.expire_idle(now, limit)
        {
            self.cli.kill_all();
        }
        self.hub.drop_stale(now);
    }

    pub fn shutdown(&self) {
        self.hub.close();
        let _op = self.op();
        self.hub.cut_off(CUT_BY_SHUTDOWN);
        self.cli.kill_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::testing::Data;

    const LIMIT: Duration = Duration::from_secs(10 * 60);

    #[derive(Clone, Default)]
    struct FakeCli(Arc<Mutex<Vec<String>>>);

    impl FakeCli {
        fn log(&self, entry: &str) {
            self.0.lock().unwrap().push(entry.to_string());
        }
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    impl Cli for FakeCli {
        fn ask(&self, _: &str, _: bool, text: &str, _: &[AttachmentInput]) {
            self.log(&format!("ask {text}"));
        }
        fn stop(&self) {
            self.log("stop");
        }
        fn new_conversation(&self) {
            self.log("new");
        }
        fn reset_sessions(&self) {
            self.log("reset");
        }
        fn warm_up(&self) {
            self.log("warm");
        }
        fn kill_all(&self) {
            self.log("kill");
        }
    }

    fn setup() -> (Service, FakeCli, Data) {
        setup_with(Some(LIMIT))
    }

    fn setup_with(idle_limit: Option<Duration>) -> (Service, FakeCli, Data) {
        let data = Data::new();
        let (service, fake) = start(&data, idle_limit);
        (service, fake, data)
    }

    /// A server (re)started on this data folder.
    fn start(data: &Data, idle_limit: Option<Duration>) -> (Service, FakeCli) {
        let fake = FakeCli::default();
        // No file: the default provider is "cli".
        let settings = Store::new(std::env::temp_dir().join("popsearch-no-such-dir/settings.json"));
        let service = Service::new(
            Arc::new(Hub::new(data.records())),
            Box::new(fake.clone()),
            settings,
            idle_limit,
        );
        (service, fake)
    }

    fn q(text: &str) -> Question {
        Question {
            text: text.to_string(),
            model: "haiku".to_string(),
            web_search: false,
            attachments: Vec::new(),
            record: None,
        }
    }

    #[test]
    fn messages_while_claude_is_missing() {
        // `start.sh` ends the word with a newline.
        for (state, part) in [
            ("downloading\n", "내려받는 중"),
            ("no-token\n", "CLAUDE_CODE_OAUTH_TOKEN"),
            ("cannot-run\n", "실행되지 않습니다"),
            ("failed\n", "설치하지 못했습니다"),
        ] {
            assert!(missing_claude_message(state).unwrap().contains(part));
        }
        assert_eq!(missing_claude_message(""), None);
        assert_eq!(missing_claude_message("other"), None);
    }

    #[test]
    fn owner_takeover_and_session_lost() {
        let (service, fake, _data) = setup();
        assert_eq!(service.ask("a", false, &q("0")), Err(SessionLost));
        assert!(fake.take().is_empty());

        assert_eq!(service.ask("a", true, &q("1")), Ok(true));
        assert_eq!(fake.take(), ["new", "ask 1"]);
        assert_eq!(service.ask("a", true, &q("2")), Ok(false));
        assert_eq!(service.ask("a", false, &q("3")), Ok(false));
        assert_eq!(fake.take(), ["ask 2", "ask 3"]);

        assert_eq!(service.ask("b", false, &q("4")), Err(SessionLost));
        service.new_conversation("b");
        service.reset_sessions("b");
        assert!(fake.take().is_empty());
        assert_eq!(service.hub.owner().as_deref(), Some("a"));

        // "a" has an answer in flight: it is told about the takeover.
        assert_eq!(service.ask("b", true, &q("5")), Ok(true));
        assert_eq!(fake.take(), ["new", "ask 5"]);
        let a = service.hub.events_after("a", 0);
        assert_eq!(a.len(), 1);
        assert!(a[0].data.contains("popsearch://error"));
        assert!(a[0].data.contains("다른 창에서 새 질문을 시작해 중단되었습니다."));

        // Finished answer: no error on takeover.
        service.hub.emit("popsearch://done", serde_json::json!({}));
        assert_eq!(service.ask("a", true, &q("6")), Ok(true));
        assert_eq!(service.hub.events_after("b", 0).len(), 1);

        fake.take();
        service.new_conversation("a");
        service.reset_sessions("a");
        assert_eq!(fake.take(), ["new", "reset"]);
    }

    #[test]
    fn warm_up_once_and_idle_stop() {
        let (service, fake, _data) = setup();
        service.reset_sessions("a");
        assert_eq!(fake.take(), ["reset"]);
        service.page_opened();
        assert!(fake.take().is_empty());

        service.reap(Instant::now() + LIMIT);
        assert_eq!(fake.take(), ["kill"]);
        service.page_opened();
        service.page_opened();
        assert_eq!(fake.take(), ["warm"]);

        service.shutdown();
        assert_eq!(fake.take(), ["kill"]);
        assert_eq!(service.ask("a", true, &q("x")), Err(SessionLost));
        assert!(fake.take().is_empty());
    }

    #[test]
    fn no_idle_limit_keeps_the_cli() {
        let (service, fake, _data) = setup_with(None);
        service.page_opened();
        assert_eq!(service.ask("a", true, &q("1")), Ok(true));
        service.hub.emit("popsearch://done", serde_json::json!({}));
        fake.take();
        service.reap(Instant::now() + Duration::from_secs(365 * 24 * 60 * 60));
        assert!(fake.take().is_empty());
        assert!(service.hub.has_sessions());
        assert_eq!(service.hub.owner().as_deref(), Some("a"));
    }

    /// A question as the web page sends it.
    fn turn(text: &str, conversation_id: Option<i64>, seen: serde_json::Value) -> Question {
        let record = serde_json::json!({
            "conversationId": conversation_id,
            "question": text,
            "images": ["data:image/png;base64,AAAA"],
            "seen": seen,
        });
        Question {
            record: Some(serde_json::from_value(record).unwrap()),
            ..q(text)
        }
    }

    fn chunk(service: &Service, text: &str) {
        service.hub.emit("popsearch://chunk", serde_json::json!({ "text": text }));
    }

    fn done(service: &Service) {
        service.hub.emit("popsearch://done", serde_json::json!({ "model": "claude-test" }));
    }

    fn events(service: &Service, client: &str) -> Vec<serde_json::Value> {
        service
            .hub
            .events_after(client, 0)
            .iter()
            .map(|f| serde_json::from_str(&f.data).unwrap())
            .collect()
    }

    /// Every saved conversation as its answers, oldest first.
    fn saved(data: &Data) -> Vec<Vec<String>> {
        let records = data.records();
        let mut ids: Vec<i64> = records.list("", 100).unwrap().iter().map(|c| c.id).collect();
        ids.sort();
        ids.iter()
            .map(|id| records.get(*id).unwrap().messages.into_iter().map(|m| m.answer).collect())
            .collect()
    }

    fn resume(service: &Service, client: &str) -> serde_json::Value {
        serde_json::to_value(service.resume(client)).unwrap()
    }

    fn haiku(n: usize) -> serde_json::Value {
        serde_json::json!({ "haiku": n })
    }

    #[test]
    fn saved_on_done_before_the_event() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q1", None, haiku(1))).unwrap();
        chunk(&service, "one ");
        chunk(&service, "two");
        done(&service);
        done(&service);
        let all = events(&service, "a");
        assert_eq!(all.len(), 3);
        let id = all[2]["payload"]["conversationId"].as_i64().unwrap();
        let detail = data.records().get(id).unwrap();
        let m = &detail.messages[0];
        assert_eq!(detail.provider, "cli");
        assert_eq!((m.question.as_str(), m.answer.as_str()), ("q1", "one two"));
        assert_eq!(m.images.len(), 1);
        assert_eq!(m.model_id.as_deref(), Some("claude-test"));

        service.ask("a", false, &turn("q2", Some(id), haiku(2))).unwrap();
        chunk(&service, "three");
        done(&service);
        assert_eq!(saved(&data), [["one two", "three"]]);

        // An error saves nothing and keeps what the sessions have seen.
        service.ask("a", false, &turn("q3", Some(id), haiku(3))).unwrap();
        chunk(&service, "x");
        service.hub.emit("popsearch://error", serde_json::json!({ "message": "boom" }));
        service.shutdown();
        assert_eq!(saved(&data), [["one two", "three"]]);
    }

    #[test]
    fn failed_save_has_no_conversation_id() {
        let (service, _fake, data) = setup();
        // No such conversation: the foreign key fails.
        service.ask("a", true, &turn("q", Some(99), haiku(1))).unwrap();
        done(&service);
        let all = events(&service, "a");
        assert_eq!(all.len(), 1);
        assert!(all[0]["payload"].get("conversationId").is_none());
        assert!(saved(&data).is_empty());
        assert_eq!(resume(&service, "b"), serde_json::Value::Null);
    }

    #[test]
    fn cut_by_new_conversation_once() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        chunk(&service, "part");
        // Another window's new conversation does not stop the answer.
        service.new_conversation("b");
        assert!(saved(&data).is_empty());
        service.new_conversation("a");
        chunk(&service, "late");
        done(&service);
        service.new_conversation("a");
        service.shutdown();
        assert_eq!(saved(&data), [[format!("part{CUT_BY_NEW}")]]);
        assert_eq!(events(&service, "a").len(), 1);
    }

    #[test]
    fn cut_by_reset_once() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        chunk(&service, "part");
        service.reset_sessions("a");
        done(&service);
        service.new_conversation("a");
        assert_eq!(saved(&data), [[format!("part{CUT_BY_NEW}")]]);
    }

    #[test]
    fn cut_by_takeover_once() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        chunk(&service, "part");
        service.ask("b", true, &turn("other", None, haiku(1))).unwrap();
        chunk(&service, "new");
        done(&service);
        let note = "\n\n(다른 창에서 새 질문을 시작해 중단된 답변입니다)";
        assert_eq!(saved(&data), [[format!("part{note}")], ["new".to_string()]]);
    }

    #[test]
    fn cut_by_shutdown_once() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        chunk(&service, "part");
        service.hub.close();
        // The CLI ending with the server does not drop the turn.
        service.hub.emit("popsearch://error", serde_json::json!({ "message": "exit" }));
        service.shutdown();
        done(&service);
        service.shutdown();
        let note = "\n\n(서버가 종료되어 중단된 답변입니다)";
        assert_eq!(saved(&data), [[format!("part{note}")]]);
    }

    #[test]
    fn stop_only_for_the_owner_while_running() {
        let (service, fake, _data) = setup();
        service.stop("a");
        assert!(fake.take().is_empty());
        service.ask("a", true, &q("1")).unwrap();
        fake.take();
        service.stop("b");
        assert!(fake.take().is_empty());
        service.stop("a");
        assert_eq!(fake.take(), ["stop"]);
        done(&service);
        service.stop("a");
        assert!(fake.take().is_empty());
    }

    #[test]
    fn stopped_turn_is_saved_once() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        chunk(&service, "part");
        service.stop("a");
        chunk(&service, "\n\n(중단된 답변입니다)");
        service.hub.emit("popsearch://done", serde_json::json!({ "model": null, "stopped": true }));
        service.shutdown();
        assert_eq!(saved(&data), [["part\n\n(중단된 답변입니다)"]]);
        assert_eq!(events(&service, "a").len(), 3);
    }

    #[test]
    fn lost_session_forgets_what_was_seen() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        done(&service);
        assert_eq!(resume(&service, "a")["seen"], haiku(1));
        let id = data.records().current().unwrap().id;
        service.ask("a", false, &turn("q2", Some(id), haiku(2))).unwrap();
        chunk(&service, "(중단된 답변입니다)");
        service.hub.emit(
            "popsearch://done",
            serde_json::json!({ "model": null, "stopped": true, "sessionLost": true }),
        );
        assert_eq!(saved(&data)[0].len(), 2);
        assert_eq!(resume(&service, "a")["seen"], serde_json::json!({}));
    }

    #[test]
    fn resume_while_running() {
        let (service, fake, data) = setup();
        service.ask("a", true, &turn("q1", None, haiku(1))).unwrap();
        done(&service);
        let id = data.records().list("", 1).unwrap()[0].id;
        service.ask("a", false, &turn("q2", Some(id), haiku(2))).unwrap();
        chunk(&service, "first ");
        fake.take();

        let reply = resume(&service, "b");
        assert!(fake.take().is_empty());
        assert_eq!(reply["conversation"]["id"], id);
        assert_eq!(reply["conversation"]["messages"].as_array().unwrap().len(), 1);
        assert_eq!(reply["seen"], haiku(1));
        assert_eq!(reply["running"]["question"], "q2");
        assert_eq!(reply["running"]["model"], "haiku");
        assert_eq!(reply["running"]["web"], false);

        let a = events(&service, "a");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0]["payload"]["message"], "다른 창에서 이어서 보고 있습니다.");
        chunk(&service, "second");
        done(&service);
        let b = events(&service, "b");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0]["payload"]["text"], "first ");
        assert_eq!(b[1]["payload"]["text"], "second");
        assert_eq!(b[2]["payload"]["conversationId"], id);
        assert_eq!(events(&service, "a").len(), 1);
        assert_eq!(saved(&data)[0][1], "first second");
    }

    #[test]
    fn voice_is_forwarded_and_not_saved() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        service.hub.emit("popsearch://voice", serde_json::json!({ "text": "spoken" }));
        chunk(&service, "written");
        resume(&service, "b");
        done(&service);
        let b = events(&service, "b");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0]["event"], "popsearch://voice");
        assert_eq!(b[0]["payload"]["text"], "spoken");
        assert_eq!(saved(&data), [["written"]]);
    }

    #[test]
    fn resume_first_turn() {
        let (service, _fake, _data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        let reply = resume(&service, "b");
        assert_eq!(reply["conversation"], serde_json::Value::Null);
        assert_eq!(reply["seen"], serde_json::json!({}));
        assert_eq!(reply["running"]["question"], "q");
    }

    #[test]
    fn resume_when_idle() {
        let (service, fake, data) = setup();
        assert_eq!(resume(&service, "b"), serde_json::Value::Null);
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        done(&service);
        fake.take();
        let reply = resume(&service, "b");
        assert!(fake.take().is_empty());
        assert_eq!(reply["conversation"]["messages"][0]["question"], "q");
        assert_eq!(reply["running"], serde_json::Value::Null);
        assert_eq!(reply["seen"], haiku(1));
        assert_eq!(service.hub.owner().as_deref(), Some("b"));
        assert_eq!(service.ask("b", false, &q("next")), Ok(false));
        done(&service);

        data.age_current(59 * 60 * 1000);
        assert_ne!(resume(&service, "c"), serde_json::Value::Null);
        data.age_current(2 * 60 * 1000);
        assert_eq!(resume(&service, "d"), serde_json::Value::Null);
        assert_eq!(service.hub.owner().as_deref(), Some("c"));
    }

    #[test]
    fn resume_after_new_conversation_and_delete() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        done(&service);
        // Cleared by any page, also one that owns no session.
        service.new_conversation("b");
        assert_eq!(resume(&service, "c"), serde_json::Value::Null);
        assert_eq!(service.hub.owner().as_deref(), Some("a"));

        service.ask("a", false, &turn("q2", None, haiku(1))).unwrap();
        done(&service);
        let id = data.records().current().unwrap().id;
        service.hub.delete_conversation(id).unwrap();
        assert_eq!(resume(&service, "c"), serde_json::Value::Null);

        // The freed id is reused: the sessions do not hold that conversation.
        let entry = crate::records::Entry {
            conversation_id: None,
            provider: "api",
            model: "haiku",
            question: "api",
            images: &[],
            answer: "a",
            sources: &[],
            web: false,
            model_id: None,
        };
        assert_eq!(data.records().add(&entry), Ok(id));
        let reply = resume(&service, "c");
        assert_eq!(reply["seen"], serde_json::json!({}));
        assert_eq!(service.hub.owner().as_deref(), Some("a"));
    }

    #[test]
    fn delete_while_running_starts_a_new_conversation() {
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
        done(&service);
        let id = data.records().current().unwrap().id;
        service.ask("a", false, &turn("q2", Some(id), haiku(2))).unwrap();
        chunk(&service, "kept");
        service.hub.delete_conversation(id).unwrap();
        done(&service);
        assert_eq!(saved(&data), [["kept"]]);
    }

    #[test]
    fn resume_after_restart() {
        let data = Data::new();
        {
            let (service, _fake) = start(&data, None);
            service.ask("a", true, &turn("q", None, haiku(1))).unwrap();
            done(&service);
            service.shutdown();
        }
        let (service, _fake) = start(&data, None);
        let reply = resume(&service, "b");
        assert_eq!(reply["conversation"]["messages"][0]["question"], "q");
        assert_eq!(reply["seen"], serde_json::json!({}));
        assert_eq!(service.hub.owner(), None);
    }

    #[test]
    fn seen_lives_with_the_sessions() {
        let both = serde_json::json!({ "haiku": 1, "sonnet:web": 1 });
        // A takeover keeps only the asked context.
        let (service, _fake, data) = setup();
        service.ask("a", true, &turn("q", None, both.clone())).unwrap();
        done(&service);
        assert_eq!(resume(&service, "b")["seen"], haiku(1));
        let id = data.records().current().unwrap().id;
        // The owner keeps all of them; its web question keys by ":web".
        service.ask("b", false, &turn("q2", Some(id), both.clone())).unwrap();
        done(&service);
        assert_eq!(resume(&service, "c")["seen"], both);
        let web = Question {
            web_search: true,
            model: "sonnet".to_string(),
            ..turn("q3", Some(id), both.clone())
        };
        service.ask("d", true, &web).unwrap();
        done(&service);
        assert_eq!(resume(&service, "e")["seen"], serde_json::json!({ "sonnet:web": 1 }));

        // Reset and idle stop forget it, and the ownership stays.
        service.reset_sessions("e");
        assert_eq!(resume(&service, "f")["seen"], serde_json::json!({}));
        assert_eq!(service.hub.owner().as_deref(), Some("e"));
        service.ask("e", false, &turn("q4", Some(id), haiku(4))).unwrap();
        done(&service);
        service.reap(Instant::now() + LIMIT);
        assert_eq!(resume(&service, "g")["seen"], serde_json::json!({}));
        assert_eq!(service.hub.owner(), None);
    }
}
