use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::AppState;

#[tauri::command]
pub fn ai_get_model_status(state: State<AppState>, model_id: Option<String>) -> serde_json::Value {
    state.ai.get_model_status(model_id.as_deref())
}

#[tauri::command]
pub fn ai_start_download(
    app: AppHandle,
    state: State<AppState>,
    model_id: Option<String>,
) -> serde_json::Value {
    // Return immediately. A GB-sized GGUF download on the IPC/blocking pool
    // freezes the UI (progress events + invoke waiting for the whole file).
    let ai = state.ai.clone();
    match std::thread::Builder::new()
        .name("ai-model-download".into())
        .spawn(move || {
            let _ = ai.download_or_repair(Some(&app), model_id.as_deref());
        }) {
        Ok(_) => serde_json::json!({ "success": true }),
        Err(e) => serde_json::json!({
            "success": false,
            "error": format!("Could not start download thread: {e}")
        }),
    }
}

#[tauri::command]
pub fn ai_cancel_download(state: State<AppState>) -> bool {
    state.ai.cancel_download()
}

#[tauri::command]
pub fn ai_delete_model(state: State<AppState>, model_id: Option<String>) -> serde_json::Value {
    state.ai.delete_model(model_id.as_deref())
}

#[tauri::command]
pub fn ai_set_model(state: State<AppState>, model_id: String) -> crate::ai::catalog::ModelInfo {
    state.ai.set_model(&model_id)
}

#[tauri::command]
pub fn ai_get_available_models(state: State<AppState>) -> Vec<crate::ai::catalog::ModelInfo> {
    state.ai.get_available_models()
}

#[tauri::command]
pub fn ai_get_system_stats(
    state: State<AppState>,
    device: Option<String>,
) -> crate::ai::catalog::SystemStats {
    state
        .ai
        .get_system_stats(device.as_deref().unwrap_or("gpu"))
}

#[tauri::command]
pub fn ai_load_model(state: State<AppState>) -> bool {
    let ai = state.ai.clone();
    std::thread::spawn(move || {
        ai.load_model();
    });
    true
}

#[tauri::command]
pub fn ai_unload_model(state: State<AppState>) -> bool {
    state.ai.unload_model()
}

#[tauri::command]
pub async fn ai_infer_vision(
    state: State<'_, AppState>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    // Dedicated AI thread, not the IPC blocking pool — a 1–30s vision call on
    // that pool starves thumbnails/library commands and the UI hitchs.
    let ai = state.ai.clone();
    Ok(crate::ai::manager::infer_async(ai, payload).await)
}

#[tauri::command]
pub fn ai_get_error_log(state: State<AppState>) -> Vec<String> {
    state.ai.get_error_log()
}

#[tauri::command]
pub fn ai_clear_error_log(state: State<AppState>) -> bool {
    state.ai.clear_error_log();
    true
}

#[tauri::command]
pub fn ai_open_models_directory(app: AppHandle, state: State<AppState>) -> bool {
    let dir = state.ai.models_dir(None);
    let _ = std::fs::create_dir_all(&dir);
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<String>)
        .is_ok()
}

#[tauri::command]
pub fn ai_add_custom_model(
    state: State<AppState>,
    payload: serde_json::Value,
) -> serde_json::Value {
    state.ai.add_custom_model(payload)
}

#[tauri::command]
pub fn ai_remove_custom_model(state: State<AppState>, model_id: String) -> serde_json::Value {
    state.ai.remove_custom_model(&model_id)
}

#[tauri::command]
pub fn ai_validate_model_repo(state: State<AppState>, repo: String) -> serde_json::Value {
    state.ai.validate_model_repo(&repo)
}

#[tauri::command]
pub fn ai_search_hf_models(state: State<AppState>, query: String) -> serde_json::Value {
    state.ai.search_hf_models(&query)
}
