//! Same fields, defaults and normalisation as `src-tauri/src/settings.rs`.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub provider: String,
    pub web_search: bool,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_true")]
    pub capture_selection: bool,
    #[serde(default = "default_model")]
    pub default_model: String,
    #[serde(default = "default_true")]
    pub autostart: bool,
    #[serde(default = "default_auto")]
    pub api_model_version: String,
}

fn default_auto() -> String {
    "auto".to_string()
}

fn default_model() -> String {
    "haiku".to_string()
}

fn normalize_default_model(m: &str) -> String {
    match m {
        "sonnet" | "opus" => m.to_string(),
        _ => "haiku".to_string(),
    }
}

fn default_true() -> bool {
    true
}

fn default_hotkey() -> String {
    "CommandOrControl+Shift+Space".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "cli".to_string(),
            web_search: false,
            hotkey: default_hotkey(),
            capture_selection: true,
            default_model: default_model(),
            autostart: true,
            api_model_version: default_auto(),
        }
    }
}

/// `settings.json` in the data folder.
#[derive(Clone)]
pub struct Store {
    path: PathBuf,
    writing: Arc<Mutex<()>>,
}

impl Store {
    pub fn new(path: PathBuf) -> Store {
        Store {
            path,
            writing: Arc::new(Mutex::new(())),
        }
    }

    pub fn get(&self) -> Settings {
        let mut s = fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default();
        s.default_model = normalize_default_model(&s.default_model);
        s
    }

    pub fn set(&self, settings: Settings) -> Result<(), String> {
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let provider = if settings.provider == "api" { "api" } else { "cli" };
        let normalized = Settings {
            provider: provider.to_string(),
            hotkey: self.get().hotkey,
            default_model: normalize_default_model(&settings.default_model),
            ..settings
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
        let temp = self.path.with_extension("json.tmp");
        fs::write(&temp, text).map_err(|e| e.to_string())?;
        fs::rename(&temp, &self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("popsearch-settings-{name}-{}", std::process::id()));
        (Store::new(dir.join("settings.json")), dir)
    }

    #[test]
    fn defaults_without_a_file() {
        let (store, _) = temp_store("none");
        let s = store.get();
        assert_eq!(s.provider, "cli");
        assert!(!s.web_search);
        assert_eq!(s.hotkey, "CommandOrControl+Shift+Space");
        assert!(s.capture_selection);
        assert_eq!(s.default_model, "haiku");
        assert!(s.autostart);
        assert_eq!(s.api_model_version, "auto");
    }

    #[test]
    fn missing_fields_get_defaults() {
        let s: Settings = serde_json::from_str(r#"{"provider":"api","web_search":true}"#).unwrap();
        assert_eq!(s.hotkey, "CommandOrControl+Shift+Space");
        assert!(s.capture_selection && s.autostart);
        assert_eq!(s.default_model, "haiku");
        assert_eq!(s.api_model_version, "auto");
    }

    #[test]
    fn set_normalizes_and_keeps_hotkey() {
        let (store, dir) = temp_store("set");
        let settings = Settings {
            provider: "other".to_string(),
            web_search: true,
            hotkey: "Alt+X".to_string(),
            default_model: "gpt".to_string(),
            ..Settings::default()
        };
        store.set(settings).unwrap();
        let s = store.get();
        assert_eq!(s.provider, "cli");
        assert!(s.web_search);
        assert_eq!(s.hotkey, "CommandOrControl+Shift+Space");
        assert_eq!(s.default_model, "haiku");
        assert!(!dir.join("settings.json.tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
