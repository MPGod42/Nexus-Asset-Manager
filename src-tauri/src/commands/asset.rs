use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tauri_plugin_opener::OpenerExt;

use crate::drag::{get_drag_icon_path, open_with_dialog};
use crate::mime::category_for_ext;
use crate::paths::{generate_asset_id, to_asset_url};

use super::{now_ms, AppState};

#[tauri::command]
pub fn asset_start_drag(
    window: WebviewWindow,
    state: State<AppState>,
    file_or_files: serde_json::Value,
    _icon_url: Option<String>,
) {
    let paths: Vec<PathBuf> = match &file_or_files {
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .collect(),
        serde_json::Value::String(s) => {
            let p = PathBuf::from(s);
            if p.exists() {
                vec![p]
            } else {
                vec![]
            }
        }
        _ => vec![],
    };
    if paths.is_empty() {
        return;
    }
    let icon = get_drag_icon_path(&state.data_dir, &paths[0]);
    let _ = drag::start_drag(
        &window,
        drag::DragItem::Files(paths),
        drag::Image::File(icon),
        |_, _| {},
        drag::Options::default(),
    );
}

#[tauri::command]
pub fn asset_open_in_explorer(app: AppHandle, file_path: String) {
    let p = PathBuf::from(&file_path);
    if p.exists() {
        let _ = app.opener().reveal_item_in_dir(&p);
    }
}

#[tauri::command]
pub fn asset_open_external(app: AppHandle, file_path: String) {
    let p = PathBuf::from(&file_path);
    if p.exists() {
        let _ = app
            .opener()
            .open_path(p.to_string_lossy().to_string(), None::<String>);
    }
}

#[tauri::command]
pub fn asset_open_native(app: AppHandle, file_path: String) -> serde_json::Value {
    let p = PathBuf::from(&file_path);
    if !p.exists() {
        return serde_json::json!({ "success": false, "error": "File does not exist" });
    }
    match app
        .opener()
        .open_path(p.to_string_lossy().to_string(), None::<String>)
    {
        Ok(()) => serde_json::json!({ "success": true }),
        Err(e) => {
            open_with_dialog(&p);
            serde_json::json!({ "success": true, "fallback": e.to_string() })
        }
    }
}

#[tauri::command]
pub fn asset_open_with(file_path: String) -> bool {
    let p = PathBuf::from(&file_path);
    if !p.exists() {
        return false;
    }
    open_with_dialog(&p);
    true
}

#[tauri::command]
pub fn asset_get_file_stats(file_path: String) -> Option<serde_json::Value> {
    let meta = std::fs::metadata(&file_path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let created = meta
        .created()
        .ok()
        .or_else(|| meta.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(modified);
    Some(serde_json::json!({ "size": meta.len(), "modifiedAt": modified, "createdAt": created }))
}

#[tauri::command]
pub fn asset_rename(
    state: State<AppState>,
    asset_id: String,
    new_name: String,
) -> serde_json::Value {
    let existing = match state.db.lock().unwrap().get_asset_by_id(&asset_id) {
        Some(a) => a,
        None => {
            return serde_json::json!({ "success": false, "error": "Asset not found in library" })
        }
    };
    let trimmed = new_name.trim().to_string();
    if trimmed.is_empty() {
        return serde_json::json!({ "success": false, "error": "File name cannot be empty" });
    }
    if trimmed.chars().any(|c| r#"\/:*?"<>|"#.contains(c)) {
        return serde_json::json!({ "success": false, "error": "File name contains invalid characters (/ \\ : * ? \" < > |)" });
    }
    let old_path = PathBuf::from(&existing.path);
    let dir = old_path.parent().unwrap_or(Path::new("."));
    let mut final_name = trimmed.clone();
    let mut final_path = dir.join(&final_name);
    let mut auto_renamed = false;
    if old_path.canonicalize().ok() == final_path.canonicalize().ok()
        && old_path.file_name().and_then(|s| s.to_str()) == Some(&trimmed)
    {
        return serde_json::json!({ "success": true, "oldId": asset_id, "newAsset": existing });
    }
    if old_path.to_string_lossy().to_lowercase() != final_path.to_string_lossy().to_lowercase()
        && final_path.exists()
    {
        let ext = final_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let base = final_path
            .file_stem()
            .and_then(|e| e.to_str())
            .unwrap_or("file");
        let mut counter = 1;
        loop {
            let cand = if ext.is_empty() {
                dir.join(format!("{base}_{counter}"))
            } else {
                dir.join(format!("{base}_{counter}.{ext}"))
            };
            if !cand.exists() {
                final_name = cand.file_name().unwrap().to_string_lossy().to_string();
                final_path = cand;
                auto_renamed = true;
                break;
            }
            counter += 1;
        }
    }
    if std::fs::rename(&old_path, &final_path).is_err() {
        return serde_json::json!({ "success": false, "error": "Failed to rename file" });
    }
    let new_id = generate_asset_id(&final_path.to_string_lossy());
    let new_ext = final_path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    let new_cat = category_for_ext(new_ext.trim_start_matches('.'));
    let mut new_thumb = existing.thumbnail_url.clone();
    let old_thumb = state.sync.thumbnail_path(&asset_id);
    let new_thumb_path = state.sync.thumbnail_path(&new_id);
    if old_thumb.exists() {
        let _ = std::fs::rename(&old_thumb, &new_thumb_path);
        new_thumb = Some(to_asset_url(&new_thumb_path.to_string_lossy()));
    }
    let updated = state.db.lock().unwrap().rename_asset(
        &asset_id,
        &new_id,
        &final_name,
        &final_path.to_string_lossy(),
        &new_ext,
        new_cat,
        new_thumb.as_deref(),
    );
    serde_json::json!({
        "success": true,
        "oldId": asset_id,
        "autoRenamed": auto_renamed,
        "originalRequestedName": trimmed,
        "newAsset": updated
    })
}

#[tauri::command]
pub fn asset_delete(app: AppHandle, state: State<AppState>, asset_id: String) -> serde_json::Value {
    let existing = state.db.lock().unwrap().get_asset_by_id(&asset_id);
    let file_path = existing.as_ref().map(|e| e.path.clone()).or_else(|| {
        if Path::new(&asset_id).exists() {
            Some(asset_id.clone())
        } else {
            None
        }
    });
    if let Some(fp) = file_path {
        if Path::new(&fp).exists() {
            let _ = trash::delete(&fp);
        }
    }
    if let Some(ex) = &existing {
        state.db.lock().unwrap().delete_asset_by_id(&asset_id);
        state.db.lock().unwrap().record_directory_scan_complete(
            &ex.dir_path,
            &ex.dir_path,
            now_ms(),
            0,
        );
    }
    let thumb = state.sync.thumbnail_path(&asset_id);
    let _ = std::fs::remove_file(thumb);
    let _ = app.emit("asset:removed", &asset_id);
    serde_json::json!({ "success": true })
}

#[tauri::command]
pub fn asset_save_metadata(
    state: State<AppState>,
    asset_id: String,
    metadata: serde_json::Value,
) -> bool {
    state
        .db
        .lock()
        .unwrap()
        .update_asset_metadata(&asset_id, &metadata);
    true
}
