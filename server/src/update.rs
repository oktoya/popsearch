//! The settings page's update button. The server only writes a request file; the
//! `updater` container (compose.yaml) does the update and writes a status file.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

/// A `pulling` or `restarting` status older than this is left over from a failed run.
const BUSY_SECONDS: u64 = 10 * 60;
const STATES: [&str; 5] = ["pulling", "uptodate", "restarting", "done", "error"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub enabled: bool,
    pub version: &'static str,
    pub revision: String,
    pub built: String,
    pub state: String,
    /// Unix seconds; 0 when idle.
    pub at: u64,
    pub message: String,
}

pub fn status(dir: Option<&Path>) -> UpdateStatus {
    let dir = dir.filter(|d| d.is_dir());
    let (state, at, message) = dir
        .and_then(read_status)
        .unwrap_or_else(|| ("idle".to_string(), 0, String::new()));
    UpdateStatus {
        enabled: dir.is_some(),
        version: env!("CARGO_PKG_VERSION"),
        revision: crate::env_value("POPSEARCH_REVISION").unwrap_or_else(|| "dev".to_string()),
        built: crate::env_value("POPSEARCH_BUILT").unwrap_or_default(),
        state,
        at,
        message,
    }
}

/// One line: `state<TAB>unix_seconds<TAB>message`.
fn read_status(dir: &Path) -> Option<(String, u64, String)> {
    let text = fs::read_to_string(dir.join("status")).ok()?;
    let mut parts = text.lines().next()?.splitn(3, '\t');
    let state = parts.next().filter(|s| STATES.contains(s))?;
    let at = parts.next()?.parse().ok()?;
    let message = parts.next().unwrap_or_default();
    Some((state.to_string(), at, message.to_string()))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn start(dir: Option<&Path>) -> Result<(), String> {
    let Some(dir) = dir.filter(|d| d.is_dir()) else {
        return Err("업데이트 도우미(updater)가 없습니다".to_string());
    };
    let request = dir.join("request");
    let busy = read_status(dir).is_some_and(|(state, at, _)| {
        matches!(state.as_str(), "pulling" | "restarting") && now().saturating_sub(at) < BUSY_SECONDS
    });
    if request.exists() || busy {
        return Err("이미 업데이트 중입니다".to_string());
    }
    let temp = dir.join("request.tmp");
    fs::write(&temp, now().to_string())
        .and_then(|()| fs::rename(&temp, &request))
        .map_err(|e| format!("업데이트 요청을 쓸 수 없습니다: {e}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A shared folder of its own, removed on drop.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir()
                .join(format!("popsearch-update-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn write_status(&self, line: &str) {
            fs::write(self.0.join("status"), line).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn disabled() {
        let missing = std::env::temp_dir().join("popsearch-update-no-such-dir");
        for dir in [None, Some(missing.as_path())] {
            assert!(!status(dir).enabled);
            assert_eq!(start(dir).unwrap_err(), "업데이트 도우미(updater)가 없습니다");
        }
        assert!(!missing.exists());
    }

    #[test]
    fn idle() {
        let dir = Dir::new("idle");
        let read = status(Some(&dir.0));
        assert!(read.enabled);
        assert_eq!((read.state.as_str(), read.at), ("idle", 0));
        for garbled in ["", "nonsense", "pulling", "pulling\tsoon\t", "other\t1\t"] {
            dir.write_status(garbled);
            assert_eq!(status(Some(&dir.0)).state, "idle", "{garbled:?}");
        }
    }

    #[test]
    fn parses_status() {
        let dir = Dir::new("parse");
        dir.write_status("error\t1700000000\tpull failed\n");
        let read = status(Some(&dir.0));
        assert_eq!(read.state, "error");
        assert_eq!(read.at, 1_700_000_000);
        assert_eq!(read.message, "pull failed");
        dir.write_status("uptodate\t1700000001\t\n");
        let read = status(Some(&dir.0));
        assert_eq!((read.state.as_str(), read.message.as_str()), ("uptodate", ""));
    }

    #[test]
    fn start_creates_request_once() {
        let dir = Dir::new("start");
        start(Some(&dir.0)).unwrap();
        assert!(dir.0.join("request").exists());
        assert!(!dir.0.join("request.tmp").exists());
        assert_eq!(start(Some(&dir.0)).unwrap_err(), "이미 업데이트 중입니다");
    }

    #[test]
    fn busy_state() {
        let dir = Dir::new("busy");
        for state in ["pulling", "restarting"] {
            dir.write_status(&format!("{state}\t{}\t\n", now()));
            assert_eq!(start(Some(&dir.0)).unwrap_err(), "이미 업데이트 중입니다");
        }
        dir.write_status(&format!("pulling\t{}\t\n", now() - BUSY_SECONDS - 1));
        start(Some(&dir.0)).unwrap();
    }
}
