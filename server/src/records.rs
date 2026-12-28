//! The history database and the pointer to the current conversation.
//!
//! Lock order: the hub lock may be held while calling in here, never the other
//! way round. `current.json` is only touched while the database is locked.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::history::{self, ConversationDetail, ConversationSummary, History, Source};

/// How long after its last turn a conversation is shown again to a new page.
const RESUME_WINDOW_MS: i64 = 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Current {
    conversation_id: i64,
    at: i64,
}

/// One finished (or cut off) turn.
pub struct Entry<'a> {
    pub conversation_id: Option<i64>,
    pub provider: &'a str,
    pub model: &'a str,
    pub question: &'a str,
    pub images: &'a [String],
    pub answer: &'a str,
    pub sources: &'a [Source],
    pub web: bool,
    pub model_id: Option<&'a str>,
}

pub struct Records {
    db: History,
    current: PathBuf,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn write_current(path: &Path, current: &Current) -> std::io::Result<()> {
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec(current)?)?;
    fs::rename(&temp, path)
}

fn read_current(path: &Path) -> Option<Current> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

impl Records {
    pub fn new(db: History, data: &Path) -> Records {
        Records {
            db,
            current: data.join("current.json"),
        }
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.db.0.lock().map_err(|e| e.to_string())
    }

    /// Saves a turn and makes its conversation the current one.
    pub fn add(&self, entry: &Entry) -> Result<i64, String> {
        let db = self.db()?;
        let id = history::add(
            &db,
            entry.conversation_id,
            entry.provider,
            entry.model,
            entry.question,
            entry.images,
            entry.answer,
            entry.sources,
            entry.web,
            entry.model_id,
        )
        .map_err(|e| e.to_string())?;
        let current = Current {
            conversation_id: id,
            at: now_ms(),
        };
        // The turn is saved either way; only showing it again would be lost.
        if write_current(&self.current, &current).is_err() {
            eprintln!("popsearch-server: cannot write current.json");
        }
        Ok(id)
    }

    pub fn list(&self, query: &str, limit: i64) -> Result<Vec<ConversationSummary>, String> {
        history::list(&*self.db()?, query, limit).map_err(|e| e.to_string())
    }

    pub fn get(&self, id: i64) -> Result<ConversationDetail, String> {
        history::get(&*self.db()?, id).map_err(|e| e.to_string())
    }

    pub fn delete(&self, id: i64) -> Result<(), String> {
        let db = self.db()?;
        history::delete(&db, id).map_err(|e| e.to_string())?;
        if read_current(&self.current).is_some_and(|c| c.conversation_id == id) {
            let _ = fs::remove_file(&self.current);
        }
        Ok(())
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<(), String> {
        history::set_pinned(&*self.db()?, id, pinned).map_err(|e| e.to_string())
    }

    pub fn reorder_pins(&self, ids: &[i64]) -> Result<(), String> {
        history::reorder_pins(&*self.db()?, ids).map_err(|e| e.to_string())
    }

    pub fn clear_current(&self) {
        let _db = self.db();
        let _ = fs::remove_file(&self.current);
    }

    /// The current conversation, when its last turn is at most an hour old.
    pub fn current(&self) -> Option<ConversationDetail> {
        let db = self.db().ok()?;
        let current = read_current(&self.current)?;
        if now_ms().saturating_sub(current.at) > RESUME_WINDOW_MS {
            return None;
        }
        history::get(&db, current.conversation_id).ok()
    }
}

#[cfg(test)]
pub mod testing {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A data folder of its own, removed on drop.
    pub struct Data(pub PathBuf);

    impl Data {
        pub fn new() -> Data {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("popsearch-data-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Data(dir)
        }

        /// Opens the folder as a starting server does.
        pub fn records(&self) -> Arc<Records> {
            let db = history::open_at(&self.0.join("history.db")).unwrap();
            Arc::new(Records::new(db, &self.0))
        }

        pub fn age_current(&self, ms: i64) {
            let path = self.0.join("current.json");
            let mut current = read_current(&path).unwrap();
            current.at -= ms;
            write_current(&path, &current).unwrap();
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
