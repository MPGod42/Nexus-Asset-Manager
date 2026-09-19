use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use super::AppState;

#[tauri::command]
pub fn toggle_devtools(window: WebviewWindow) -> bool {
    if window.is_devtools_open() {
        let _ = window.close_devtools();
    } else {
        let _ = window.open_devtools();
    }
    true
}

#[tauri::command]
pub fn open_devtools(window: WebviewWindow) -> bool {
    let _ = window.open_devtools();
    true
}

#[tauri::command]
pub fn app_get_data_path(state: State<AppState>) -> String {
    state.data_dir.to_string_lossy().to_string()
}

#[tauri::command]
pub async fn dialog_open_folder(app: AppHandle) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Select Folder to Mount to Library")
            .blocking_pick_folder()
            .map(|p| p.to_string())
    })
    .await
    .ok()
    .flatten()
}
