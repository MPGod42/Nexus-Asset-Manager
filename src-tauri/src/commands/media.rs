use std::path::Path;

use tauri::State;

use crate::media::{get_playable_url, get_preview_image_url};

use super::AppState;

#[tauri::command]
pub async fn media_get_playable_url(
    state: State<'_, AppState>,
    file_path: String,
    force_transcode: Option<bool>,
) -> Result<String, String> {
    let data_dir = state.data_dir.clone();
    let force = force_transcode.unwrap_or(false);
    tokio::task::spawn_blocking(move || get_playable_url(&data_dir, Path::new(&file_path), force))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn media_get_preview_image_url(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<String, String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || get_preview_image_url(&data_dir, Path::new(&file_path)))
        .await
        .map_err(|e| e.to_string())
}
