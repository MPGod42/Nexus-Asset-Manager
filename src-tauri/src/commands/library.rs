use tauri::State;

use crate::database::LibraryFolderRecord;
use crate::paths::{remove_thumbnail_files, thumbnail_file_usable, to_asset_url};

use super::AppState;

#[tauri::command]
pub async fn library_scan_folder(
    state: State<'_, AppState>,
    folder_path: String,
    force_rescan: Option<bool>,
) -> Result<serde_json::Value, String> {
    let force = force_rescan.unwrap_or(false);
    let sync = state.sync.clone();
    tokio::task::spawn_blocking(move || {
        // A manual scan is allowed while auto-sync is off, but it must not
        // silently re-enable file watching. Resuming auto-sync owns that policy.
        if !sync.is_sync_paused() {
            sync.watch_folder(&folder_path);
        }
        sync.enqueue_folder_discovery(&folder_path, force, "", "");
        serde_json::json!({ "success": true, "folderPath": folder_path, "count": 0 })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn library_check_folder_conflict(
    state: State<AppState>,
    folder_path: String,
) -> Option<crate::database::HierarchyConflict> {
    state
        .db
        .lock()
        .unwrap()
        .check_hierarchy_conflict(&folder_path)
}

#[tauri::command]
pub fn library_resume_scan(state: State<AppState>, folder_path: String) -> bool {
    state.sync.resume_folder_scan(&folder_path);
    true
}

#[tauri::command]
pub fn library_get_queue_stats(state: State<AppState>) -> serde_json::Value {
    state.sync.get_queue_stats()
}

#[tauri::command]
pub fn library_get_sync_paused(state: State<AppState>) -> bool {
    state.sync.is_sync_paused()
}

#[tauri::command]
pub fn library_set_sync_paused(state: State<AppState>, paused: bool) -> bool {
    state.sync.set_sync_paused(paused);
    true
}

#[tauri::command]
pub fn library_cancel_scan(state: State<AppState>, folder_path: Option<String>) {
    state.sync.cancel_scan(folder_path.as_deref());
}

#[tauri::command]
pub fn library_watch_folder(state: State<AppState>, folder_path: String) -> bool {
    state.sync.watch_folder(&folder_path)
}

#[tauri::command]
pub fn library_unwatch_folder(state: State<AppState>, folder_path: String) -> bool {
    state.sync.unwatch_folder(&folder_path)
}

#[tauri::command]
pub async fn library_remove_folder(
    state: State<'_, AppState>,
    folder_id_or_path: String,
) -> Result<bool, String> {
    let sync = state.sync.clone();
    tokio::task::spawn_blocking(move || sync.remove_folder(&folder_id_or_path))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn library_get_initial_state(
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let db = state.db.clone();
    let sync = state.sync.clone();
    let thumb_dir = state.sync.get_cache_dir();
    tokio::task::spawn_blocking(move || {
        sync.heal_stale_scanning_folders();
        let (mut assets, folders) = {
            let db = db.lock().unwrap();
            (db.get_assets_in_mounted_folders(), db.get_mounted_folders())
        };
        for item in &mut assets {
            if matches!(item.category.as_str(), "3d" | "video" | "image" | "audio") {
                let p = thumb_dir.join(format!("{}.webp", item.id));
                let usable = thumbnail_file_usable(&p);
                let is_dirty = !item.is_custom_thumbnail
                    && item.thumbnail_mtime > 0
                    && item.modified_at > item.thumbnail_mtime + 1000;
                if usable && !is_dirty {
                    item.thumbnail_url = Some(to_asset_url(&p.to_string_lossy()));
                    item.thumbnail_status = "ready".into();
                } else if item.thumbnail_status == "error" && !is_dirty {
                    // Known failure — leave it skipped so a restart does not
                    // immediately hang on the same file and starve the rest.
                    item.thumbnail_url = None;
                    if usable {
                        remove_thumbnail_files(&p);
                    }
                } else {
                    item.thumbnail_url = None;
                    item.thumbnail_status = "pending".into();
                    if is_dirty || !usable {
                        remove_thumbnail_files(&p);
                    }
                }
            }
        }
        // Start startup reconciliation AFTER capturing the initial snapshot and
        // once the frontend has mounted its Tauri event listeners.
        sync.ensure_startup_reconciliation();
        serde_json::json!({ "assets": assets, "folders": folders })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn library_get_mounted_folders(state: State<AppState>) -> Vec<LibraryFolderRecord> {
    state.db.lock().unwrap().get_mounted_folders()
}

#[tauri::command]
pub async fn library_save_mounted_folders(
    state: State<'_, AppState>,
    folders: Vec<LibraryFolderRecord>,
) -> Result<bool, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        db.lock().unwrap().save_mounted_folders(&folders);
        true
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn library_clear_database(state: State<'_, AppState>) -> Result<bool, String> {
    let sync = state.sync.clone();
    tokio::task::spawn_blocking(move || {
        sync.clear_database();
        true
    })
    .await
    .map_err(|e| e.to_string())
}
