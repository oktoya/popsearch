use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What the CLI provider needs from its host app (desktop or web server).
pub trait Host: Clone + Send + 'static {
    fn emit(&self, event: &str, payload: serde_json::Value);
    fn web_search(&self) -> bool;
    fn default_model(&self) -> String;
}

pub const SYSTEM_PROMPT: &str = "You are PopSearch, a fast answer assistant opened from a desktop search bar. Answer in the language of the user's question. Be concise and direct; lead with the answer. Never invent facts, names, or relationships: if you are not sure about any fact, say plainly that you are not certain instead of guessing, and suggest turning on web search when it would help. Use Markdown when it helps (lists, tables, code blocks). Code blocks must always state the language. If the content of a code block itself contains a line of three backticks, fence that block with four or more backticks (one more than the longest backtick run inside). When you use web search, include the most relevant source URLs inline as Markdown links, using only URLs that appear in your search results; never invent or guess URLs. If you did not search, do not write URLs unless you are certain they exist. When the user asks for images or videos, give direct links to the pages or videos you found (for example YouTube links) instead of only suggesting search terms. For image or video requests, do not stop at search result page links: without being asked, open the most relevant result pages with your web fetch tool and give the direct image URLs (or video URLs) found in them, so they can be previewed. For photos of a person, thing, or place, prefer news articles and profile pages over Wikipedia, which often has no photo. When you use the web fetch tool to find images, explicitly ask it to list the page's og:image URL and every main-content image URL (img src) exactly as written, with their captions; a general summary request drops image URLs. If a page gives no usable image URL, open the next result, up to four pages in total, before saying you could not find one. When the user asks for images, files, or links that are inside a specific web page, open that page with your web fetch tool and give the URLs exactly as they appear in the fetched content; complete protocol-relative URLs (starting with //) with https:, and relative paths with the page's origin. Prefer the page's main content images over icons. Always write URLs as Markdown links like [title](URL) or wrap a bare URL in angle brackets like <URL>, so that text next to a URL is never mistaken for part of it. Spoken version: only when the user asks to hear the answer (for example \"말로 설명해줘\", \"읽어줘\", \"소리 내서 알려줘\", \"말로 떠먹여줘\", \"read it to me\") or the message carries the marker described below, begin your reply with <popsearch-voice>...</popsearch-voice>, then give the full normal written answer after it, as you would without this request. Both parts are in the language of the question itself. The app reads the voice part aloud and does not show it, so the written answer must stand on its own and must not mention it. Write the voice part the way a person would say it: two to four short sentences with the key points, with no Markdown, lists, code, URLs, emoji or symbols, and with units and abbreviations in a form that sounds natural. If you search the web first, write nothing before the search; begin the voice part once you have the results. Without the marker, the request must say that it is to be spoken, read out or heard: a plain \"설명해줘\", \"알려줘\" or \"떠먹여줘\" (which only asks for an easy explanation) is not such a request, and neither is a question about reading or speech itself. A message that ends with the marker <popsearch-spoken/> comes from a spoken conversation, where the user is listening: your reply to it must always begin with the voice part, whatever the message is about, unless it asks for text only. This holds for short answers, follow-up questions and requests for code, tables or lists too: then the voice part says in plain words what you made or found, and the written answer gives the rest. The app adds the marker; it applies only to the message that carries it, and you must never mention it. Never use the tag otherwise.";

pub const NOT_FOUND_MSG: &str =
    "Claude Code CLI를 찾을 수 없습니다. claude 명령을 설치하거나 POPSEARCH_CLAUDE_BIN을 지정하세요.";

#[derive(Debug, PartialEq)]
pub enum CliEvent {
    Chunk(String),
    Status(Option<String>),
    Model(String),
    Done,
    Error(String),
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct AttachmentInput {
    pub kind: String,
    pub media_type: Option<String>,
    pub data: Option<String>,
    pub text: Option<String>,
    pub name: String,
}

pub fn build_message_line(text: &str, attachments: &[AttachmentInput]) -> String {
    let content = if attachments.is_empty() {
        serde_json::Value::String(text.to_string())
    } else {
        let mut blocks: Vec<serde_json::Value> = Vec::new();
        for a in attachments.iter().filter(|a| a.kind == "image") {
            blocks.push(serde_json::json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": a.media_type.clone().unwrap_or_default(),
                    "data": a.data.clone().unwrap_or_default()
                }
            }));
        }
        for a in attachments.iter() {
            if a.kind == "pdf" {
                blocks.push(serde_json::json!({
                    "type": "document",
                    "source": {
                        "type": "base64",
                        "media_type": "application/pdf",
                        "data": a.data.clone().unwrap_or_default()
                    },
                    "title": a.name
                }));
            } else if a.kind == "text" {
                blocks.push(serde_json::json!({
                    "type": "document",
                    "source": {
                        "type": "text",
                        "media_type": "text/plain",
                        "data": a.text.clone().unwrap_or_default()
                    },
                    "title": a.name
                }));
            }
        }
        if !text.trim().is_empty() {
            blocks.push(serde_json::json!({ "type": "text", "text": text }));
        }
        serde_json::Value::Array(blocks)
    };
    serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": content }
    })
    .to_string()
}

pub fn parse_line(line: &str) -> Option<CliEvent> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    match v.get("type")?.as_str()? {
        "stream_event" => {
            let ev = v.get("event")?;
            let ev_type = ev.get("type")?.as_str()?;
            if ev_type == "message_start" {
                // Messages of sub-calls carry the parent tool use id; only the main answer counts.
                if v.get("parent_tool_use_id").is_some_and(|p| !p.is_null()) {
                    return None;
                }
                let model = ev.get("message")?.get("model")?.as_str()?;
                return Some(CliEvent::Model(model.to_string()));
            }
            if ev_type == "content_block_start" {
                let block = ev.get("content_block")?;
                if block.get("type")?.as_str()? != "tool_use" {
                    return None;
                }
                return match block.get("name")?.as_str()? {
                    "WebSearch" => Some(CliEvent::Status(Some("🔎 웹 검색 중…".to_string()))),
                    "WebFetch" => Some(CliEvent::Status(Some("🌐 페이지 읽는 중…".to_string()))),
                    _ => None,
                };
            }
            if ev_type != "content_block_delta" {
                return None;
            }
            let delta = ev.get("delta")?;
            if delta.get("type")?.as_str()? != "text_delta" {
                return None;
            }
            Some(CliEvent::Chunk(delta.get("text")?.as_str()?.to_string()))
        }
        "result" => {
            if v.get("is_error").and_then(|b| b.as_bool()) == Some(true) {
                let msg = v
                    .get("result")
                    .and_then(|r| r.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("CLI 오류가 발생했습니다")
                    .to_string();
                Some(CliEvent::Error(msg))
            } else {
                Some(CliEvent::Done)
            }
        }
        _ => None,
    }
}

fn is_file(p: &Path) -> bool {
    p.is_file()
}

pub fn find_claude_bin() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("POPSEARCH_CLAUDE_BIN") {
        let p = PathBuf::from(v);
        if is_file(&p) {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if cfg!(windows) {
        for d in &dirs {
            let p = d.join("claude.exe");
            if is_file(&p) {
                return Some(p);
            }
        }
        for d in &dirs {
            if is_file(&d.join("claude.cmd")) {
                let p = d
                    .join("node_modules")
                    .join("@anthropic-ai")
                    .join("claude-code")
                    .join("bin")
                    .join("claude.exe");
                if is_file(&p) {
                    return Some(p);
                }
            }
        }
        None
    } else {
        if let Some(p) = dirs.iter().map(|d| d.join("claude")).find(|p| is_file(p)) {
            return Some(p);
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        unix_fallback_claude_paths(home.as_deref())
            .into_iter()
            .find(|p| is_file(p))
    }
}

fn unix_fallback_claude_paths(home: Option<&Path>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = home {
        v.push(h.join(".local").join("bin").join("claude"));
        v.push(h.join(".claude").join("local").join("claude"));
    }
    v.push(PathBuf::from("/opt/homebrew/bin/claude"));
    v.push(PathBuf::from("/usr/local/bin/claude"));
    v
}

pub fn normalize_model(model: &str) -> &'static str {
    match model {
        "sonnet" => "sonnet",
        "opus" => "opus",
        _ => "haiku",
    }
}

fn tools_args(web_search: bool) -> Vec<&'static str> {
    if web_search {
        vec!["--tools", "WebSearch,WebFetch", "--allowedTools", "WebSearch,WebFetch"]
    } else {
        vec!["--tools", ""]
    }
}

fn effort_for(model: &str) -> &'static str {
    if model == "haiku" {
        "low"
    } else {
        "medium"
    }
}

const STOPPED_NOTE: &str = "(중단된 답변입니다)";

/// How long a stopped turn may take to end before its session is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The fence that `text` leaves open, with its indentation.
fn open_fence(text: &str) -> Option<&str> {
    let mut open: Option<(char, usize, &str)> = None;
    for line in text.lines() {
        let rest = line.trim_start();
        let Some(c) = rest.chars().next().filter(|c| *c == '`' || *c == '~') else {
            continue;
        };
        let len = rest.chars().take_while(|x| *x == c).count();
        match open {
            None if len >= 3 => {
                let indent = line.len() - rest.len();
                open = Some((c, len, &line[..indent + len]));
            }
            Some((oc, olen, _)) if c == oc && len >= olen && rest.trim_end().len() == len => {
                open = None;
            }
            _ => {}
        }
    }
    open.map(|(_, _, fence)| fence)
}

/// What is appended to a stopped answer of which `text` has been shown.
pub fn stop_note(text: &str) -> String {
    if text.is_empty() {
        return STOPPED_NOTE.to_string();
    }
    match open_fence(text) {
        Some(fence) => {
            let newline = if text.ends_with('\n') { "" } else { "\n" };
            format!("{newline}{fence}\n\n{STOPPED_NOTE}")
        }
        None => format!("\n\n{STOPPED_NOTE}"),
    }
}

const VOICE_OPEN: &str = "<popsearch-voice>";
const VOICE_CLOSE: &str = "</popsearch-voice>";
/// A first sentence shorter than this waits for the next one.
const SHORT_CHARS: usize = 12;

/// A part of the answer: shown, or only read aloud.
#[derive(Debug, PartialEq)]
enum Piece {
    Text(String),
    Voice(String),
    /// Finished sentences of the spoken version, while its block is still coming.
    VoicePart(String),
}

/// The end of the last finished sentence of `text` (as `sentences()` in `src/speak.ts`) after
/// its first `given` bytes, which have been passed on; `given` if there is none to pass on.
fn finished_end(text: &str, given: usize) -> usize {
    let (mut end, mut count, mut after_mark) = (0, 0, false);
    for (i, c) in text.char_indices() {
        if c == '\n' || (after_mark && c.is_whitespace()) {
            let cut = text[..i].trim_end().len();
            if cut > end {
                end = cut;
                count += 1;
            }
        }
        after_mark = matches!(c, '.' | '!' | '?' | '。' | '…');
    }
    if given == 0 && count == 1 && text[..end].chars().count() < SHORT_CHARS {
        return 0;
    }
    end.max(given)
}

/// Separates the spoken version from the text deltas of a turn.
#[derive(Default)]
struct VoiceSplit {
    /// Not yet decided: a possible start of the opening tag, or whitespace
    /// while nothing has been shown.
    pending: String,
    /// The voice block being received.
    block: Option<String>,
    /// The first block has ended; later ones are removed.
    taken: bool,
    /// Text of the first block, unless empty.
    voice: Option<String>,
    /// Bytes of the first block, without its leading whitespace, given as parts.
    given: usize,
    shown: bool,
    skip_space: bool,
}

impl VoiceSplit {
    fn feed(&mut self, delta: &str) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut buf = std::mem::take(&mut self.pending);
        buf.push_str(delta);
        loop {
            if let Some(block) = self.block.as_mut() {
                block.push_str(&buf);
                let Some(end) = block.find(VOICE_CLOSE) else {
                    if !self.taken {
                        let text = block.trim_start();
                        let end = finished_end(text, self.given);
                        if end > self.given {
                            pieces.push(Piece::VoicePart(text[self.given..end].to_string()));
                            self.given = end;
                        }
                    }
                    break;
                };
                buf = block.split_off(end + VOICE_CLOSE.len());
                block.truncate(end);
                self.end_block(&mut pieces);
                self.skip_space = true;
                continue;
            }
            if self.skip_space {
                buf = buf.trim_start().to_string();
                if buf.is_empty() {
                    break;
                }
                self.skip_space = false;
            }
            if let Some(start) = buf.find(VOICE_OPEN) {
                let rest = buf.split_off(start + VOICE_OPEN.len());
                buf.truncate(start);
                // Whitespace before the tag of an answer that has shown nothing is dropped.
                if self.shown || !buf.trim().is_empty() {
                    self.show(buf, &mut pieces);
                }
                self.block = Some(String::new());
                buf = rest;
                continue;
            }
            // The tag is ASCII, so a matching suffix starts at a char boundary.
            let partial = (1..VOICE_OPEN.len())
                .rev()
                .find(|&n| buf.ends_with(&VOICE_OPEN[..n]))
                .unwrap_or(0);
            let end = buf.len() - partial;
            if !self.shown && buf[..end].trim().is_empty() {
                self.pending = buf;
            } else {
                self.pending = buf.split_off(end);
                self.show(buf, &mut pieces);
            }
            break;
        }
        pieces
    }

    /// What is left when the answer ends normally.
    fn finish(&mut self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        if self.block.is_some() {
            self.end_block(&mut pieces);
        }
        let rest = std::mem::take(&mut self.pending);
        self.show(rest, &mut pieces);
        // An answer of nothing but the spoken version is shown as well.
        if !self.shown
            && let Some(voice) = self.voice.clone()
        {
            self.show(voice, &mut pieces);
        }
        pieces
    }

    fn end_block(&mut self, pieces: &mut Vec<Piece>) {
        let block = self.block.take().unwrap_or_default();
        if std::mem::replace(&mut self.taken, true) {
            return;
        }
        let text = block.trim();
        if !text.is_empty() {
            self.voice = Some(text.to_string());
            pieces.push(Piece::Voice(text.to_string()));
        }
    }

    fn show(&mut self, text: String, pieces: &mut Vec<Piece>) {
        if text.is_empty() {
            return;
        }
        self.shown |= !text.trim().is_empty();
        pieces.push(Piece::Text(text));
    }
}

/// What the reader keeps about the running turn.
#[derive(Default)]
struct Output {
    status_shown: bool,
    /// Model of the first main assistant message of the turn.
    model: Option<String>,
    /// The visible answer as emitted so far.
    text: String,
    split: VoiceSplit,
    /// Chunks that arrived after a stop, needed if the answer finished anyway.
    held: String,
}

/// State of a session, shared with its reader and stop threads.
#[derive(Default)]
struct Shared {
    in_flight: AtomicBool,
    stopping: AtomicBool,
    killed: AtomicBool,
    /// Number of the turn last sent.
    turn: AtomicU64,
    /// Held while emitting, so that nothing of a turn follows its ending.
    output: Mutex<Output>,
}

impl Shared {
    fn output(&self) -> MutexGuard<'_, Output> {
        self.output.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Emit<'a> = dyn Fn(&str, serde_json::Value) + 'a;

fn emit_status_null(out: &mut Output, emit: &Emit) {
    if out.status_shown {
        out.status_shown = false;
        emit("popsearch://status", serde_json::json!({ "text": serde_json::Value::Null }));
    }
}

fn emit_pieces(out: &mut Output, pieces: Vec<Piece>, with_voice: bool, emit: &Emit) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => {
                emit_status_null(out, emit);
                out.text.push_str(&text);
                emit("popsearch://chunk", serde_json::json!({ "text": text }));
            }
            Piece::Voice(text) if with_voice => {
                emit_status_null(out, emit);
                emit("popsearch://voice", serde_json::json!({ "text": text }));
            }
            Piece::VoicePart(text) if with_voice => {
                emit_status_null(out, emit);
                emit("popsearch://voice-part", serde_json::json!({ "text": text }));
            }
            Piece::Voice(_) | Piece::VoicePart(_) => {}
        }
    }
}

/// The ending of a stopped turn. The caller has taken `in_flight`.
fn end_stopped(out: &mut Output, session_lost: bool, emit: &Emit) {
    emit_status_null(out, emit);
    let note = stop_note(&out.text);
    emit("popsearch://chunk", serde_json::json!({ "text": note }));
    let mut done = serde_json::json!({ "model": out.model, "stopped": true });
    if session_lost {
        done["sessionLost"] = true.into();
    }
    emit("popsearch://done", done);
    *out = Output::default();
}

fn handle_line(shared: &Shared, line: &str, emit: &Emit) {
    let Some(event) = parse_line(line) else {
        return;
    };
    let mut out = shared.output();
    if shared.killed.load(Ordering::SeqCst) {
        return;
    }
    match event {
        CliEvent::Chunk(text) => {
            if !shared.in_flight.load(Ordering::SeqCst) {
                return;
            }
            if shared.stopping.load(Ordering::SeqCst) {
                out.held.push_str(&text);
                return;
            }
            let pieces = out.split.feed(&text);
            emit_pieces(&mut out, pieces, true, emit);
        }
        CliEvent::Status(text) => {
            if !shared.in_flight.load(Ordering::SeqCst) || shared.stopping.load(Ordering::SeqCst) {
                return;
            }
            out.status_shown = text.is_some();
            emit("popsearch://status", serde_json::json!({ "text": text }));
        }
        CliEvent::Model(model) => {
            out.model.get_or_insert(model);
        }
        CliEvent::Done => {
            if !shared.in_flight.swap(false, Ordering::SeqCst) {
                return;
            }
            // A turn that finished before the stop took effect is not read aloud.
            let stopping = shared.stopping.swap(false, Ordering::SeqCst);
            let held = std::mem::take(&mut out.held);
            let mut pieces = out.split.feed(&held);
            pieces.extend(out.split.finish());
            emit_pieces(&mut out, pieces, !stopping, emit);
            emit("popsearch://done", serde_json::json!({ "model": out.model }));
            *out = Output::default();
        }
        CliEvent::Error(message) => {
            if !shared.in_flight.swap(false, Ordering::SeqCst) {
                return;
            }
            if shared.stopping.swap(false, Ordering::SeqCst) {
                end_stopped(&mut out, false, emit);
            } else {
                *out = Output::default();
                emit("popsearch://error", serde_json::json!({ "message": message }));
            }
        }
    }
}

/// The process has ended.
fn handle_exit(shared: &Shared, emit: &Emit) {
    let mut out = shared.output();
    if !shared.in_flight.swap(false, Ordering::SeqCst) || shared.killed.load(Ordering::SeqCst) {
        return;
    }
    if shared.stopping.swap(false, Ordering::SeqCst) {
        end_stopped(&mut out, true, emit);
    } else {
        emit(
            "popsearch://error",
            serde_json::json!({ "message": "CLI 프로세스가 종료되었습니다" }),
        );
    }
}

pub struct CliSession {
    child: Child,
    stdin: Option<ChildStdin>,
    shared: Arc<Shared>,
    exited: Arc<AtomicBool>,
}

impl CliSession {
    pub fn spawn<H: Host>(app: &H, model: &str, web_search: bool) -> Result<CliSession, String> {
        let bin = find_claude_bin().ok_or_else(|| NOT_FOUND_MSG.to_string())?;
        let mut cmd = Command::new(bin);
        cmd.args(["-p", "--model", model, "--effort", effort_for(model)]);
        cmd.args(tools_args(web_search));
        cmd.args([
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--system-prompt",
            SYSTEM_PROMPT,
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--verbose",
        ]);
        cmd.current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd.spawn().map_err(|e| format!("CLI 실행 실패: {e}"))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let shared = Arc::new(Shared::default());
        let exited = Arc::new(AtomicBool::new(false));

        if let Some(stderr) = stderr {
            std::thread::spawn(move || {
                let mut r = BufReader::new(stderr);
                let mut buf = String::new();
                while matches!(r.read_line(&mut buf), Ok(n) if n > 0) {
                    buf.clear();
                }
            });
        }

        if let Some(stdout) = stdout {
            let app = app.clone();
            let shared = shared.clone();
            let exited = exited.clone();
            std::thread::spawn(move || {
                let emit = |event: &str, payload: serde_json::Value| app.emit(event, payload);
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    handle_line(&shared, &line, &emit);
                }
                exited.store(true, Ordering::SeqCst);
                handle_exit(&shared, &emit);
            });
        } else {
            exited.store(true, Ordering::SeqCst);
        }

        Ok(CliSession {
            child,
            stdin,
            shared,
            exited,
        })
    }

    pub fn is_alive(&mut self) -> bool {
        if self.exited.load(Ordering::SeqCst) {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn send(&mut self, text: &str, attachments: &[AttachmentInput]) -> Result<(), String> {
        let line = build_message_line(text, attachments);
        let stdin = self.stdin.as_mut().ok_or("CLI 입력 파이프가 없습니다")?;
        self.shared.stopping.store(false, Ordering::SeqCst);
        self.shared.turn.fetch_add(1, Ordering::SeqCst);
        self.shared.in_flight.store(true, Ordering::SeqCst);
        let res = writeln!(stdin, "{line}").and_then(|_| stdin.flush());
        if let Err(e) = res {
            self.shared.in_flight.store(false, Ordering::SeqCst);
            return Err(format!("CLI에 질문을 보내지 못했습니다: {e}"));
        }
        Ok(())
    }

    /// Asks the CLI to interrupt the turn in flight.
    fn interrupt(&mut self) -> std::io::Result<()> {
        let turn = self.shared.turn.load(Ordering::SeqCst);
        let line = serde_json::json!({
            "type": "control_request",
            "request_id": format!("stop-{turn}"),
            "request": { "subtype": "interrupt" }
        });
        let stdin = self.stdin.as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?;
        writeln!(stdin, "{line}").and_then(|_| stdin.flush())
    }

    pub fn kill(&mut self) {
        self.shared.killed.store(true, Ordering::SeqCst);
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct Sessions {
    current: HashMap<(&'static str, bool), CliSession>,
    spare: Option<CliSession>,
    spare_model: &'static str,
    spare_web: bool,
}

pub struct Manager {
    inner: Arc<Mutex<Sessions>>,
}

fn web_search_on<H: Host>(app: &H) -> bool {
    app.web_search()
}

fn default_model<H: Host>(app: &H) -> &'static str {
    normalize_model(&app.default_model())
}

impl Manager {
    pub fn new() -> Manager {
        Manager {
            inner: Arc::new(Mutex::new(Sessions::default())),
        }
    }

    /// Spawn the default-model current session and spare in the background (does not block).
    pub fn warm_up<H: Host>(&self, app: &H) {
        let inner = self.inner.clone();
        let app = app.clone();
        std::thread::spawn(move || {
            let model = default_model(&app);
            let web = web_search_on(&app);
            if let Ok(s) = CliSession::spawn(&app, model, web) {
                let mut g = inner.lock().unwrap();
                if !g.current.contains_key(&(model, web)) {
                    g.current.insert((model, web), s);
                } else {
                    g.spare = Some(s);
                    g.spare_model = model;
                    g.spare_web = web;
                }
            }
            if let Ok(s) = CliSession::spawn(&app, model, web) {
                let mut g = inner.lock().unwrap();
                if g.spare.is_none() {
                    g.spare = Some(s);
                    g.spare_model = model;
                    g.spare_web = web;
                } else {
                    let mut s = s;
                    s.kill();
                }
            }
        });
    }

    fn spawn_spare_background<H: Host>(&self, app: &H) {
        let inner = self.inner.clone();
        let app = app.clone();
        std::thread::spawn(move || {
            let model = default_model(&app);
            let web = web_search_on(&app);
            if let Ok(s) = CliSession::spawn(&app, model, web) {
                let mut g = inner.lock().unwrap();
                if g.spare.is_none() {
                    g.spare = Some(s);
                    g.spare_model = model;
                    g.spare_web = web;
                } else {
                    let mut s = s;
                    s.kill();
                }
            }
        });
    }

    pub fn ask<H: Host>(
        &self,
        app: &H,
        model: &str,
        web: bool,
        text: &str,
        attachments: &[AttachmentInput],
    ) {
        let model = normalize_model(model);
        let key = (model, web);
        let result = (|| -> Result<(), String> {
            let mut g = self.inner.lock().unwrap();
            let alive = g.current.get_mut(&key).map(|s| s.is_alive()).unwrap_or(false);
            if !alive {
                if let Some(mut old) = g.current.remove(&key) {
                    old.kill();
                }
                g.current.insert(key, CliSession::spawn(app, model, web)?);
            }
            g.current.get_mut(&key).unwrap().send(text, attachments)
        })();
        if let Err(message) = result {
            app.emit("popsearch://error", serde_json::json!({ "message": message }));
        }
    }

    pub fn new_conversation<H: Host>(&self, app: &H) {
        {
            let mut g = self.inner.lock().unwrap();
            for (_, mut old) in g.current.drain() {
                old.kill();
            }
            let model = default_model(app);
            if let Some(mut s) = g.spare.take() {
                if g.spare_model == model && g.spare_web == web_search_on(app) {
                    let web = g.spare_web;
                    g.current.insert((model, web), s);
                } else {
                    s.kill();
                }
            }
        }
        self.spawn_spare_background(app);
    }

    /// Stops the answer in flight, if any. Returns at once; the turn ends with events.
    pub fn stop<H: Host>(&self, app: &H) {
        let mut g = self.inner.lock().unwrap();
        for session in g.current.values_mut() {
            let shared = session.shared.clone();
            // Set before the write: the reader must know why the turn ends.
            if !shared.in_flight.load(Ordering::SeqCst)
                || shared.stopping.swap(true, Ordering::SeqCst)
            {
                continue;
            }
            let turn = shared.turn.load(Ordering::SeqCst);
            let delay = match session.interrupt() {
                Ok(()) => STOP_TIMEOUT,
                Err(_) => Duration::ZERO,
            };
            let inner = self.inner.clone();
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                kill_stopped(&inner, &app, &shared, turn);
            });
        }
    }

    /// Kill every session and spawn fresh ones (used when the web search setting changes).
    pub fn reset_sessions<H: Host>(&self, app: &H) {
        self.kill_all();
        self.warm_up(app);
    }

    pub fn kill_all(&self) {
        let mut g = self.inner.lock().unwrap();
        for (_, mut s) in g.current.drain() {
            s.kill();
        }
        if let Some(mut s) = g.spare.take() {
            s.kill();
        }
    }
}

/// Ends a stopped turn by killing its session, unless the turn has ended or the
/// session is gone.
fn kill_stopped<H: Host>(inner: &Mutex<Sessions>, app: &H, shared: &Arc<Shared>, turn: u64) {
    {
        let mut g = inner.lock().unwrap();
        let Some(key) = g
            .current
            .iter()
            .find(|(_, s)| Arc::ptr_eq(&s.shared, shared))
            .map(|(key, _)| *key)
        else {
            return;
        };
        if shared.turn.load(Ordering::SeqCst) != turn
            || !shared.in_flight.swap(false, Ordering::SeqCst)
        {
            return;
        }
        if let Some(mut session) = g.current.remove(&key) {
            session.kill();
        }
    }
    let emit = |event: &str, payload: serde_json::Value| app.emit(event, payload);
    end_stopped(&mut shared.output(), true, &emit);
}

// Detection is done in the frontend (src/main.ts); this mirror is kept in sync and tested.
#[allow(dead_code)]
pub fn is_auth_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    [
        "failed to authenticate",
        "auth login",
        "/login",
        "not logged in",
        "oauth token",
        "authentication_error",
        "invalid api key",
    ]
    .iter()
    .any(|p| m.contains(p))
}

static LOGIN_RUNNING: AtomicBool = AtomicBool::new(false);

const LOGIN_TERMINAL_HINT: &str = "터미널에서 `claude auth login`을 직접 실행해 주세요.";

fn claude_cmd(bin: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn tail_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    let n = t.chars().count();
    if n <= max {
        t.to_string()
    } else {
        t.chars().skip(n - max).collect()
    }
}

fn first_https_url(line: &str) -> Option<String> {
    let i = line.find("https://")?;
    let url: String = line[i..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '"' && *c != '\'' && *c != '<' && *c != '>')
        .collect();
    Some(url)
}

struct LoginGuard;
impl Drop for LoginGuard {
    fn drop(&mut self) {
        LOGIN_RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Runs `claude auth login` (the CLI opens the browser) and verifies with `claude auth status`.
pub fn run_login<H: Host>(app: &H) -> Result<(), String> {
    if LOGIN_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("이미 로그인 진행 중입니다.".to_string());
    }
    let _guard = LoginGuard;
    let bin = find_claude_bin().ok_or_else(|| NOT_FOUND_MSG.to_string())?;
    let mut child = claude_cmd(&bin, &["auth", "login"])
        .spawn()
        .map_err(|e| format!("CLI 실행 실패: {e}"))?;

    let output = Arc::new(Mutex::new(String::new()));
    let url_sent = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    let streams: Vec<Box<dyn std::io::Read + Send>> = vec![
        child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for stream in streams {
        let output = output.clone();
        let url_sent = url_sent.clone();
        let app = app.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if let Some(url) = first_https_url(&line) {
                    if !url_sent.swap(true, Ordering::SeqCst) {
                        app.emit("popsearch://login-url", serde_json::json!({ "url": url }));
                    }
                }
                let mut o = output.lock().unwrap();
                o.push_str(&line);
                o.push('\n');
            }
        }));
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(e) => return Err(format!("로그인 프로세스 확인 실패: {e}")),
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "로그인 시간이 초과되었습니다(5분). {LOGIN_TERMINAL_HINT}"
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    // A grandchild (e.g. the browser launcher) may keep the pipe open; wait at most 2 s for readers.
    let join_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    for r in readers {
        while !r.is_finished() && std::time::Instant::now() < join_deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if r.is_finished() {
            let _ = r.join();
        }
    }

    let mut st = claude_cmd(&bin, &["auth", "status", "--json"])
        .spawn()
        .map_err(|e| format!("CLI 실행 실패: {e}"))?;
    let mut st_out = st.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(o) = st_out.as_mut() {
            let _ = std::io::Read::read_to_string(o, &mut buf);
        }
        buf
    });
    let st_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        match st.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(_) => break,
        }
        if std::time::Instant::now() >= st_deadline {
            let _ = st.kill();
            let _ = st.wait();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let status_text = reader.join().unwrap_or_default();
    let logged_in = serde_json::from_str::<serde_json::Value>(status_text.trim())
        .ok()
        .and_then(|v| v.get("loggedIn").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    if logged_in {
        Ok(())
    } else {
        let tail = tail_chars(&output.lock().unwrap(), 300);
        Err(format!(
            "로그인이 완료되지 않았습니다. {LOGIN_TERMINAL_HINT}{}",
            if tail.is_empty() { String::new() } else { format!("\n{tail}") }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flying() -> Shared {
        let shared = Shared::default();
        shared.in_flight.store(true, Ordering::SeqCst);
        shared
    }

    fn delta(text: &str) -> String {
        serde_json::json!({
            "type": "stream_event",
            "event": { "type": "content_block_delta", "delta": { "type": "text_delta", "text": text } }
        })
        .to_string()
    }

    const SEARCH: &str = r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"WebSearch"}}}"#;
    const MODEL: &str = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-test"}}}"#;
    const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false}"#;
    const INTERRUPTED: &str = r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;

    /// The events of these lines, and of the process ending if asked. A `None`
    /// line is the stop.
    fn run(shared: &Shared, lines: &[Option<&str>], exit: bool) -> Vec<(String, serde_json::Value)> {
        let events = std::cell::RefCell::new(Vec::new());
        let emit = |event: &str, payload: serde_json::Value| {
            let name = event.trim_start_matches("popsearch://").to_string();
            events.borrow_mut().push((name, payload));
        };
        for line in lines {
            match line {
                Some(line) => handle_line(shared, line, &emit),
                None => shared.stopping.store(true, Ordering::SeqCst),
            }
        }
        if exit {
            handle_exit(shared, &emit);
        }
        events.into_inner()
    }

    fn chunk(text: &str) -> (String, serde_json::Value) {
        ("chunk".to_string(), serde_json::json!({ "text": text }))
    }

    fn status(text: Option<&str>) -> (String, serde_json::Value) {
        ("status".to_string(), serde_json::json!({ "text": text }))
    }

    fn done(payload: serde_json::Value) -> (String, serde_json::Value) {
        ("done".to_string(), payload)
    }

    #[test]
    fn stopped_turn_ends_with_the_note() {
        let (a, b) = (delta("one"), delta("late"));
        let shared = flying();
        let lines = [Some(MODEL), Some(&a), Some(SEARCH), None, Some(&b), Some(SEARCH), Some(INTERRUPTED), Some(&b)];
        assert_eq!(
            run(&shared, &lines, true),
            [
                chunk("one"),
                status(Some("🔎 웹 검색 중…")),
                status(None),
                chunk("\n\n(중단된 답변입니다)"),
                done(serde_json::json!({ "model": "claude-test", "stopped": true })),
            ]
        );
        assert!(!shared.stopping.load(Ordering::SeqCst));
    }

    #[test]
    fn finished_before_the_stop_keeps_everything() {
        let (a, b, c) = (delta("one"), delta("two"), delta("three"));
        let lines = [Some(a.as_str()), None, Some(&b), Some(&c), Some(DONE)];
        assert_eq!(
            run(&flying(), &lines, false),
            [chunk("one"), chunk("twothree"), done(serde_json::json!({ "model": null }))]
        );
    }

    fn voice(text: &str) -> (String, serde_json::Value) {
        ("voice".to_string(), serde_json::json!({ "text": text }))
    }

    /// The visible text and the voice texts of a turn of these deltas.
    fn split(deltas: &[&str]) -> (String, Vec<String>) {
        let lines: Vec<String> = deltas.iter().map(|d| delta(d)).collect();
        let mut lines: Vec<Option<&str>> = lines.iter().map(|l| Some(l.as_str())).collect();
        lines.push(Some(DONE));
        let (mut text, mut voices) = (String::new(), Vec::new());
        for (name, payload) in run(&flying(), &lines, false) {
            let part = payload["text"].as_str().unwrap_or_default();
            match name.as_str() {
                "chunk" => {
                    assert!(!part.is_empty());
                    text.push_str(part);
                }
                "voice" => voices.push(part.to_string()),
                _ => {}
            }
        }
        (text, voices)
    }

    #[test]
    fn voice_cut_anywhere() {
        let cases = [
            ("<popsearch-voice> 말 < 1 </popsearch-voice>\n\n답 a<b", "답 a<b", "말 < 1"),
            ("\n <popsearch-voice>말</popsearch-voice> 답", "답", "말"),
            ("앞 글\n<popsearch-voice>말</popsearch-voice>\n뒤", "앞 글\n뒤", "말"),
        ];
        for (full, text, spoken) in cases {
            let cuts: Vec<usize> = (0..=full.len()).filter(|&i| full.is_char_boundary(i)).collect();
            for (n, &i) in cuts.iter().enumerate() {
                for &j in &cuts[n..] {
                    assert_eq!(
                        split(&[&full[..i], &full[i..j], &full[j..]]),
                        (text.to_string(), vec![spoken.to_string()]),
                        "{full:?} cut at {i} and {j}"
                    );
                }
            }
        }
    }

    /// The voice parts and the voice text of a turn of these deltas.
    fn parts(deltas: &[&str]) -> (Vec<String>, String) {
        let lines: Vec<String> = deltas.iter().map(|d| delta(d)).collect();
        let mut lines: Vec<Option<&str>> = lines.iter().map(|l| Some(l.as_str())).collect();
        lines.push(Some(DONE));
        let (mut parts, mut voice) = (Vec::new(), String::new());
        for (name, payload) in run(&flying(), &lines, false) {
            let text = payload["text"].as_str().unwrap_or_default().to_string();
            match name.as_str() {
                "voice-part" => {
                    assert!(voice.is_empty(), "a part after the voice");
                    parts.push(text);
                }
                "voice" => voice = text,
                _ => {}
            }
        }
        (parts, voice)
    }

    #[test]
    fn voice_parts_are_finished_sentences() {
        let given = |deltas: &[&str]| parts(deltas).0;
        assert_eq!(
            given(&["<popsearch-voice>\n첫 문장은 이만큼 깁니다. ", "둘째. 셋째! 넷", "째\n\n다섯…", " 끝"]),
            ["첫 문장은 이만큼 깁니다.", " 둘째. 셋째!", " 넷째", "\n\n다섯…"]
        );
        // A short first sentence waits for the next one.
        assert_eq!(given(&["<popsearch-voice>네. ", "둘째", "입니다。 ", "셋"]), ["네. 둘째입니다。"]);
        assert_eq!(given(&["<popsearch-voice>네.\n\n  "]), Vec::<String>::new());
        // No end of a sentence without whitespace after its mark.
        assert_eq!(given(&["<popsearch-voice>원주율은 대략 3.", "14입니다."]), Vec::<String>::new());
        // Only the first block, and nothing of a block that has ended.
        assert_eq!(given(&["<popsearch-voice>첫 문장은 이만큼 깁니다. </popsearch-voice>"]), Vec::<String>::new());
        let second = ["<popsearch-voice>a</popsearch-voice>x<popsearch-voice>첫 문장은 이만큼 깁니다. ", "y"];
        assert_eq!(given(&second), Vec::<String>::new());
    }

    #[test]
    fn voice_parts_cut_anywhere_are_a_prefix_of_the_voice() {
        let full = "<popsearch-voice> \n네. 둘째 문장입니다. 셋째?  \n\n넷째 3.5… 다섯 </popsearch-voice>답";
        let spoken = "네. 둘째 문장입니다. 셋째?  \n\n넷째 3.5… 다섯";
        let cuts: Vec<usize> = (0..=full.len()).filter(|&i| full.is_char_boundary(i)).collect();
        for (n, &i) in cuts.iter().enumerate() {
            for &j in &cuts[n..] {
                let (given, voice) = parts(&[&full[..i], &full[i..j], &full[j..]]);
                assert_eq!(voice, spoken, "cut at {i} and {j}");
                assert!(spoken.starts_with(&given.concat()), "cut at {i} and {j}: {given:?}");
                if let Some(first) = given.first() {
                    assert!(first.starts_with("네. 둘째 문장입니다."), "cut at {i} and {j}: {given:?}");
                }
            }
        }
        let chars: Vec<String> = full.chars().map(String::from).collect();
        let chars: Vec<&str> = chars.iter().map(String::as_str).collect();
        assert_eq!(parts(&chars).0, ["네. 둘째 문장입니다.", " 셋째?", "  \n\n넷째 3.5…"]);
    }

    #[test]
    fn no_voice_parts_around_a_stop() {
        let a = delta("<popsearch-voice>첫 문장은 ");
        let b = delta("이만큼 깁니다. 둘째");
        for lines in [
            [Some(a.as_str()), None, Some(&b), Some(INTERRUPTED)],
            [Some(a.as_str()), None, Some(&b), Some(DONE)],
        ] {
            let events = run(&flying(), &lines, false);
            assert!(events.iter().all(|(name, _)| name != "voice-part"), "{events:?}");
        }
    }

    #[test]
    fn answers_without_a_voice_tag_are_unchanged() {
        for full in [
            "plain",
            "a < b, <p>, </popsearch-voice>, <popsearch-voic> x",
            "ends with <",
            "<popsearch",
            "  \n",
            "\n\n  indented",
            "<<popsearch-voices>",
        ] {
            assert_eq!(split(&[full]), (full.to_string(), vec![]));
            let chars: Vec<String> = full.chars().map(String::from).collect();
            let chars: Vec<&str> = chars.iter().map(String::as_str).collect();
            assert_eq!(split(&chars), (full.to_string(), vec![]));
        }
    }

    #[test]
    fn only_the_first_voice_block_is_read() {
        let full = "<popsearch-voice>one</popsearch-voice>a <popsearch-voice>two</popsearch-voice> b<popsearch-voice>three";
        assert_eq!(split(&[full]), ("a b".to_string(), vec!["one".to_string()]));
        let empty = "<popsearch-voice> </popsearch-voice>a<popsearch-voice>two</popsearch-voice>";
        assert_eq!(split(&[empty]), ("a".to_string(), vec![]));
    }

    #[test]
    fn unclosed_and_voice_only() {
        assert_eq!(
            split(&["a <popsearch-voice> said "]),
            ("a ".to_string(), vec!["said".to_string()])
        );
        let both = ("said".to_string(), vec!["said".to_string()]);
        assert_eq!(split(&["<popsearch-voice>said"]), both);
        assert_eq!(split(&["\n<popsearch-voice>said</popsearch-voice>\n"]), both);

        let lines = [delta("<popsearch-voice>said</popsearch-voice>")];
        let shared = flying();
        assert_eq!(
            run(&shared, &[Some(SEARCH), Some(&lines[0]), Some(DONE)], false),
            [
                status(Some("🔎 웹 검색 중…")),
                status(None),
                voice("said"),
                chunk("said"),
                done(serde_json::json!({ "model": null })),
            ]
        );
    }

    #[test]
    fn stop_and_the_voice_block() {
        // Stopped inside the block: it and the held text are dropped.
        for part in ["<popsearch-voice>half", "<popsearch-"] {
            let a = delta(part);
            assert_eq!(
                run(&flying(), &[Some(&a), None, Some(INTERRUPTED)], false),
                [
                    chunk("(중단된 답변입니다)"),
                    done(serde_json::json!({ "model": null, "stopped": true })),
                ]
            );
        }
        // Finished before the stop took effect: split as usual, not read.
        let (a, b) = (delta("<popsearch-voice>sa"), delta("id</popsearch-voice>\nfull"));
        assert_eq!(
            run(&flying(), &[Some(&a), None, Some(&b), Some(DONE)], false),
            [chunk("full"), done(serde_json::json!({ "model": null }))]
        );
        assert_eq!(
            run(&flying(), &[Some(&a), None, Some(DONE)], false),
            [chunk("sa"), done(serde_json::json!({ "model": null }))]
        );
    }

    #[test]
    fn prompt_names_the_tag() {
        assert!(SYSTEM_PROMPT.contains(&format!("{VOICE_OPEN}...{VOICE_CLOSE}")));
        assert!(SYSTEM_PROMPT.contains("<popsearch-spoken/>"));
    }

    #[test]
    fn exit_while_stopping_loses_the_session() {
        assert_eq!(
            run(&flying(), &[None], true),
            [
                chunk("(중단된 답변입니다)"),
                done(serde_json::json!({ "model": null, "stopped": true, "sessionLost": true })),
            ]
        );
        let events = run(&flying(), &[], true);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "error");
    }

    #[test]
    fn killed_session_emits_nothing() {
        let shared = flying();
        shared.killed.store(true, Ordering::SeqCst);
        assert!(run(&shared, &[None, Some(INTERRUPTED)], true).is_empty());
    }

    #[test]
    fn stop_note_text() {
        let note = "(중단된 답변입니다)";
        assert_eq!(stop_note(""), note);
        assert_eq!(stop_note("hello"), format!("\n\n{note}"));
        assert_eq!(stop_note("a\n```rust\nlet x;"), format!("\n```\n\n{note}"));
        assert_eq!(stop_note("````md\n```\ncode\n```\n"), format!("````\n\n{note}"));
        assert_eq!(stop_note("```\nx\n```"), format!("\n\n{note}"));
        assert_eq!(stop_note("  ~~~\nx\n```"), format!("\n  ~~~\n\n{note}"));
    }

    #[test]
    fn auth_error_detection() {
        assert!(is_auth_error("Failed to authenticate: this login reached its time limit and cannot be renewed. Run `claude auth login` to sign in again"));
        assert!(is_auth_error("Please run /login"));
        assert!(!is_auth_error("boom"));
        assert!(!is_auth_error("network error: connection reset by peer"));
    }

    #[test]
    fn unix_fallback_order() {
        let with_home = unix_fallback_claude_paths(Some(Path::new("/h")));
        assert_eq!(
            with_home,
            vec![
                PathBuf::from("/h/.local/bin/claude"),
                PathBuf::from("/h/.claude/local/claude"),
                PathBuf::from("/opt/homebrew/bin/claude"),
                PathBuf::from("/usr/local/bin/claude"),
            ]
        );
        let no_home = unix_fallback_claude_paths(None);
        assert_eq!(
            no_home,
            vec![
                PathBuf::from("/opt/homebrew/bin/claude"),
                PathBuf::from("/usr/local/bin/claude"),
            ]
        );
    }

    #[test]
    fn text_delta() {
        let l = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"안녕"}}}"#;
        assert_eq!(parse_line(l), Some(CliEvent::Chunk("안녕".to_string())));
    }

    #[test]
    fn non_text_delta_ignored() {
        let l = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{}"}}}"#;
        assert_eq!(parse_line(l), None);
    }

    #[test]
    fn result_success() {
        let l = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;
        assert_eq!(parse_line(l), Some(CliEvent::Done));
    }

    #[test]
    fn result_error() {
        let l = r#"{"type":"result","subtype":"error","is_error":true,"result":"boom"}"#;
        assert_eq!(parse_line(l), Some(CliEvent::Error("boom".to_string())));
    }

    fn att(kind: &str) -> AttachmentInput {
        AttachmentInput {
            kind: kind.to_string(),
            media_type: None,
            data: None,
            text: None,
            name: "f".to_string(),
        }
    }

    #[test]
    fn message_line_with_image() {
        let imgs = vec![AttachmentInput {
            media_type: Some("image/png".to_string()),
            data: Some("AAAA".to_string()),
            ..att("image")
        }];
        let v: serde_json::Value = serde_json::from_str(&build_message_line("hi", &imgs)).unwrap();
        let c = v["message"]["content"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0]["type"], "image");
        assert_eq!(c[0]["source"]["type"], "base64");
        assert_eq!(c[0]["source"]["media_type"], "image/png");
        assert_eq!(c[0]["source"]["data"], "AAAA");
        assert_eq!(c[1]["type"], "text");
        assert_eq!(c[1]["text"], "hi");
    }

    #[test]
    fn message_line_with_pdf() {
        let a = vec![AttachmentInput {
            media_type: Some("application/pdf".to_string()),
            data: Some("JVBER".to_string()),
            name: "a.pdf".to_string(),
            ..att("pdf")
        }];
        let v: serde_json::Value = serde_json::from_str(&build_message_line("hi", &a)).unwrap();
        let c = v["message"]["content"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0]["type"], "document");
        assert_eq!(c[0]["source"]["type"], "base64");
        assert_eq!(c[0]["source"]["media_type"], "application/pdf");
        assert_eq!(c[0]["source"]["data"], "JVBER");
        assert_eq!(c[0]["title"], "a.pdf");
        assert_eq!(c[1]["type"], "text");
    }

    #[test]
    fn message_line_with_text_doc() {
        let a = vec![AttachmentInput {
            text: Some("hello".to_string()),
            name: "a.txt".to_string(),
            ..att("text")
        }];
        let v: serde_json::Value = serde_json::from_str(&build_message_line("", &a)).unwrap();
        let c = v["message"]["content"].as_array().unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0]["type"], "document");
        assert_eq!(c[0]["source"]["type"], "text");
        assert_eq!(c[0]["source"]["media_type"], "text/plain");
        assert_eq!(c[0]["source"]["data"], "hello");
        assert_eq!(c[0]["title"], "a.txt");
    }

    #[test]
    fn message_line_without_image() {
        let v: serde_json::Value = serde_json::from_str(&build_message_line("hi", &[])).unwrap();
        assert_eq!(v["message"]["content"], "hi");
    }

    #[test]
    fn model_and_effort() {
        assert_eq!(normalize_model("sonnet"), "sonnet");
        assert_eq!(normalize_model("opus"), "opus");
        assert_eq!(normalize_model("haiku"), "haiku");
        assert_eq!(normalize_model("gpt"), "haiku");
        assert_eq!(effort_for("haiku"), "low");
        assert_eq!(effort_for("sonnet"), "medium");
        assert_eq!(effort_for("opus"), "medium");
    }

    #[test]
    fn tool_use_status() {
        let l = r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"WebSearch","input":{}}}}"#;
        assert_eq!(
            parse_line(l),
            Some(CliEvent::Status(Some("🔎 웹 검색 중…".to_string())))
        );
        let l = r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t2","name":"WebFetch","input":{}}}}"#;
        assert_eq!(
            parse_line(l),
            Some(CliEvent::Status(Some("🌐 페이지 읽는 중…".to_string())))
        );
    }

    #[test]
    fn other_block_start_ignored() {
        let l = r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#;
        assert_eq!(parse_line(l), None);
        let l = r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t3","name":"Bash","input":{}}}}"#;
        assert_eq!(parse_line(l), None);
    }

    // Line shapes captured from `claude -p --output-format stream-json --verbose
    // --include-partial-messages` (ids and usage fields trimmed).
    #[test]
    fn message_start_model() {
        let l = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-haiku-5-5","id":"msg_1","type":"message","role":"assistant","content":[],"stop_reason":null}},"session_id":"s","parent_tool_use_id":null,"uuid":"u"}"#;
        assert_eq!(
            parse_line(l),
            Some(CliEvent::Model("claude-haiku-5-5".to_string()))
        );
    }

    #[test]
    fn sub_call_and_non_stream_models_ignored() {
        let l = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-haiku-5-5"}},"parent_tool_use_id":"t1"}"#;
        assert_eq!(parse_line(l), None);
        let l = r#"{"type":"system","subtype":"init","model":"claude-haiku-5-5"}"#;
        assert_eq!(parse_line(l), None);
        let l = r#"{"type":"assistant","message":{"model":"claude-haiku-5-5","content":[]},"parent_tool_use_id":null}"#;
        assert_eq!(parse_line(l), None);
    }

    #[test]
    fn tools_args_modes() {
        assert_eq!(tools_args(false), vec!["--tools", ""]);
        assert_eq!(
            tools_args(true),
            vec!["--tools", "WebSearch,WebFetch", "--allowedTools", "WebSearch,WebFetch"]
        );
    }

    #[test]
    fn invalid_json_ignored() {
        assert_eq!(parse_line("not json"), None);
    }
}
