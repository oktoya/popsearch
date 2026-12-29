//! The signal of the iPhone shortcut that asks a page to turn the mic on.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::App;

const KEEP: Duration = Duration::from_secs(30);

/// The time of the request that waits for a page. The caller passes the time.
#[derive(Default)]
pub struct Mic {
    asked_at: Mutex<Option<Instant>>,
}

impl Mic {
    fn lock(&self) -> MutexGuard<'_, Option<Instant>> {
        self.asked_at.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new signal replaces the one that waits.
    pub fn signal(&self, now: Instant) {
        *self.lock() = Some(now);
    }

    /// True once for a signal that is not older than `KEEP`.
    pub fn take(&self, now: Instant) -> bool {
        self.lock()
            .take()
            .is_some_and(|at| now.saturating_duration_since(at) <= KEEP)
    }
}

/// `POST /api/mic`. The body is not read.
pub async fn receive(State(app): State<Arc<App>>) -> Response {
    app.mic.signal(Instant::now());
    eprintln!("popsearch-server: mic signal stored");
    app.service.hub.broadcast("mic", Value::Null);
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taken_once() {
        let mic = Mic::default();
        let now = Instant::now();
        assert!(!mic.take(now));
        mic.signal(now);
        assert!(mic.take(now));
        assert!(!mic.take(now));
    }

    #[test]
    fn expires() {
        let mic = Mic::default();
        let start = Instant::now();
        mic.signal(start);
        assert!(mic.take(start + KEEP));
        mic.signal(start);
        assert!(!mic.take(start + KEEP + Duration::from_millis(1)));
    }

    #[test]
    fn a_new_signal_replaces_the_old_one() {
        let mic = Mic::default();
        let start = Instant::now();
        mic.signal(start);
        mic.signal(start + KEEP);
        assert!(mic.take(start + KEEP + KEEP));
        assert!(!mic.take(start + KEEP + KEEP));
    }
}
