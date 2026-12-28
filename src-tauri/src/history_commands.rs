use std::fs;
use tauri::{AppHandle, Manager};

use crate::history::{self, ConversationDetail, ConversationSummary, History, Source};

pub fn open(app: &AppHandle) -> Result<History, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    history::open_at(&dir.join("history.db"))
}

#[tauri::command]
pub fn history_add(
    state: tauri::State<History>,
    conversation_id: Option<i64>,
    provider: String,
    model: String,
    question: String,
    images: Vec<String>,
    answer: String,
    sources: Option<Vec<Source>>,
    web: Option<bool>,
    model_id: Option<String>,
) -> Result<i64, String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::add(
        &conn,
        conversation_id,
        &provider,
        &model,
        &question,
        &images,
        &answer,
        &sources.unwrap_or_default(),
        web.unwrap_or(false),
        model_id.as_deref(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_list(
    state: tauri::State<History>,
    query: String,
    limit: i64,
) -> Result<Vec<ConversationSummary>, String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::list(&conn, &query, limit).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_get(state: tauri::State<History>, id: i64) -> Result<ConversationDetail, String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::get(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_delete(state: tauri::State<History>, id: i64) -> Result<(), String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::delete(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_pin(state: tauri::State<History>, id: i64, pinned: bool) -> Result<(), String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::set_pinned(&conn, id, pinned).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_reorder_pins(state: tauri::State<History>, ids: Vec<i64>) -> Result<(), String> {
    let conn = state.0.lock().map_err(|e| e.to_string())?;
    history::reorder_pins(&conn, &ids).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_text_file(path: String, content: String) -> Result<(), String> {
    fs::write(path, content).map_err(|e| e.to_string())
}
