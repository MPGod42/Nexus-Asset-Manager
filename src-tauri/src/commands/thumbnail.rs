use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, State};

use crate::database::AssetDatabase;
use crate::media::{
    generate_audio_thumbnail, generate_image_thumbnail, generate_video_thumbnail, hash_for_asset,
    save_thumbnail_data, GeneratedThumb,
};
use crate::mime::native_model_thumbnail_supported;
use crate::paths::{
    remove_thumbnail_files, thumbnail_cache_path, to_asset_url, write_thumbnail_file,
};
use crate::viewport3d;

use super::{now_ms, AppState};

#[tauri::command]
pub fn thumbnail_save(
    state: State<AppState>,
    asset_id: String,
    base64_data: String,
    is_custom: Option<bool>,
) -> Option<String> {
    let url = save_thumbnail_data(&state.data_dir, &asset_id, &base64_data)?;
    let asset = state.db.lock().unwrap().get_asset_by_id(&asset_id);
    let mtime = asset.as_ref().map(|a| a.modified_at).unwrap_or_else(now_ms);
    let hash = asset
        .as_ref()
        .map(|a| hash_for_asset(Path::new(&a.path), a.size))
        .unwrap_or_default();
    state.db.lock().unwrap().update_asset_thumbnail(
        &asset_id,
        &url,
        "ready",
        mtime,
        is_custom.unwrap_or(false),
        &hash,
    );
    Some(url)
}

async fn run_thumb_blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let work = tokio::task::spawn_blocking(f);
    match tokio::time::timeout(Duration::from_secs(25), work).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("thumbnail generation timed out".into()),
    }
}

fn sidecar_from_thumb(thumb: &GeneratedThumb, kind: &str) -> Option<serde_json::Value> {
    match kind {
        "video" => thumb
            .duration
            .map(|d| serde_json::json!({ "video": { "duration": d } })),
        "audio" => thumb
            .duration
            .map(|d| serde_json::json!({ "audio": { "duration": d } })),
        "image" => match (thumb.width, thumb.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                let megapixels = ((w as f64 * h as f64) / 1_000_000.0 * 100.0).round() / 100.0;
                let aspect = ((w as f64 / h as f64) * 100.0).round() / 100.0;
                Some(serde_json::json!({
                    "image": { "width": w, "height": h, "aspectRatio": aspect, "megapixels": megapixels }
                }))
            }
            _ => None,
        },
        _ => None,
    }
}

fn sidecar_from_mesh(
    triangles: u32,
    vertices: u32,
    mesh_count: u32,
    bounds_x: f32,
    bounds_y: f32,
    bounds_z: f32,
) -> serde_json::Value {
    serde_json::json!({
        "model3D": {
            "triangles": triangles,
            "vertices": vertices,
            "meshCount": mesh_count,
            "bounds": {
                "width": (bounds_x * 100.0).round() / 100.0,
                "height": (bounds_y * 100.0).round() / 100.0,
                "depth": (bounds_z * 100.0).round() / 100.0
            }
        }
    })
}

fn emit_metadata(app: &AppHandle, asset_id: &str, metadata: &serde_json::Value) {
    let _ = app.emit(
        "asset:updates",
        serde_json::json!([{ "id": asset_id, "metadata": metadata }]),
    );
}

fn finish_thumb(
    db: &Mutex<AssetDatabase>,
    asset_id: &str,
    file_path: &str,
    url: &str,
    sidecar: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let mut db = db.lock().unwrap();
    let asset = db.get_asset_by_id(asset_id);
    let mtime = asset.as_ref().map(|a| a.modified_at).unwrap_or_else(now_ms);
    let size = asset.as_ref().map(|a| a.size).unwrap_or(0);
    let hash = hash_for_asset(Path::new(file_path), size);
    db.update_asset_thumbnail(asset_id, url, "ready", mtime, false, &hash);
    sidecar.and_then(|patch| db.merge_asset_metadata(asset_id, patch))
}

#[tauri::command]
pub async fn thumbnail_generate_video(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_id: String,
    file_path: String,
) -> Result<Option<String>, String> {
    let data_dir = state.data_dir.clone();
    let db = state.db.clone();
    let id = asset_id.clone();
    let result = run_thumb_blocking(move || {
        let thumb = generate_video_thumbnail(&data_dir, &asset_id, Path::new(&file_path))?;
        let sidecar = sidecar_from_thumb(&thumb, "video");
        let meta = finish_thumb(&db, &asset_id, &file_path, &thumb.url, sidecar.as_ref());
        Some((thumb.url, meta))
    })
    .await?;
    if let Some((url, meta)) = result {
        if let Some(meta) = meta {
            emit_metadata(&app, &id, &meta);
        }
        Ok(Some(url))
    } else {
        Ok(None)
    }
}

#[tauri::command]
pub async fn thumbnail_generate_image(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_id: String,
    file_path: String,
) -> Result<Option<String>, String> {
    let data_dir = state.data_dir.clone();
    let db = state.db.clone();
    let id = asset_id.clone();
    let result = run_thumb_blocking(move || {
        let thumb = generate_image_thumbnail(&data_dir, &asset_id, Path::new(&file_path))?;
        let sidecar = sidecar_from_thumb(&thumb, "image");
        let meta = finish_thumb(&db, &asset_id, &file_path, &thumb.url, sidecar.as_ref());
        Some((thumb.url, meta))
    })
    .await?;
    if let Some((url, meta)) = result {
        if let Some(meta) = meta {
            emit_metadata(&app, &id, &meta);
        }
        Ok(Some(url))
    } else {
        Ok(None)
    }
}

#[tauri::command]
pub async fn thumbnail_generate_audio(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_id: String,
    file_path: String,
) -> Result<Option<String>, String> {
    let data_dir = state.data_dir.clone();
    let db = state.db.clone();
    let id = asset_id.clone();
    let result = run_thumb_blocking(move || {
        let thumb = generate_audio_thumbnail(&data_dir, &asset_id, Path::new(&file_path))?;
        let sidecar = sidecar_from_thumb(&thumb, "audio");
        let meta = finish_thumb(&db, &asset_id, &file_path, &thumb.url, sidecar.as_ref());
        Some((thumb.url, meta))
    })
    .await?;
    if let Some((url, meta)) = result {
        if let Some(meta) = meta {
            emit_metadata(&app, &id, &meta);
        }
        Ok(Some(url))
    } else {
        Ok(None)
    }
}

#[tauri::command]
pub async fn thumbnail_generate_model(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_id: String,
    file_path: String,
) -> Result<Option<String>, String> {
    let data_dir = state.data_dir.clone();
    let db = state.db.clone();
    let ext = Path::new(&file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if !native_model_thumbnail_supported(ext) {
        return Ok(None);
    }
    if crate::jobs::is_preview_active() {
        return Err("deferred: live viewport has GPU priority".into());
    }
    let id = asset_id.clone();
    let (url, meta) = run_thumb_blocking(
        move || -> Result<(String, Option<serde_json::Value>), String> {
            if crate::jobs::is_preview_active() {
                return Err("deferred: live viewport has GPU priority".to_string());
            }
            let (bytes, stats) = viewport3d::generate_model_thumbnail(&file_path, 280, 280)?;
            let path = thumbnail_cache_path(&data_dir, &asset_id);
            write_thumbnail_file(&path, &bytes).map_err(|e| e.to_string())?;
            let url = to_asset_url(&path.to_string_lossy());
            let sidecar = sidecar_from_mesh(
                stats.triangles,
                stats.vertices,
                stats.mesh_count,
                stats.bounds_x,
                stats.bounds_y,
                stats.bounds_z,
            );
            let meta = finish_thumb(&db, &asset_id, &file_path, &url, Some(&sidecar));
            Ok((url, meta))
        },
    )
    .await??;
    if let Some(meta) = meta {
        emit_metadata(&app, &id, &meta);
    }
    Ok(Some(url))
}

#[tauri::command]
pub async fn thumbnail_generate_model_angles(
    file_path: String,
    size: Option<u32>,
) -> Result<serde_json::Value, String> {
    let (screenshots, stats) = tokio::task::spawn_blocking(move || {
        viewport3d::generate_model_angles(&file_path, size.unwrap_or(560))
    })
    .await
    .map_err(|e| e.to_string())??;
    let dim_x = stats.bounds_x.max(0.001);
    let dim_y = stats.bounds_y.max(0.001);
    let dim_z = stats.bounds_z.max(0.001);
    let is_flat = dim_y < dim_x.min(dim_z) * 0.42;
    let is_tall = dim_y > dim_x.max(dim_z) * 1.45;
    let is_elongated = !is_flat && !is_tall && dim_x.max(dim_z) > dim_x.min(dim_z) * 1.8;
    Ok(serde_json::json!({
        "screenshots": screenshots,
        "profile": {
            "size": { "x": dim_x, "y": dim_y, "z": dim_z },
            "radius": stats.radius,
            "meshCount": stats.mesh_count,
            "vertexCount": stats.vertices,
            "dominantColor": { "r": 148, "g": 163, "b": 184 },
            "isMetallic": false,
            "isFlat": is_flat,
            "isTall": is_tall,
            "isElongated": is_elongated,
            "isCubic": !is_flat && !is_tall && !is_elongated,
            "internalMeshTags": []
        }
    }))
}

#[tauri::command]
pub fn thumbnail_invalidate(state: State<AppState>, asset_id: String) -> bool {
    let p = thumbnail_cache_path(&state.data_dir, &asset_id);
    remove_thumbnail_files(&p);
    state
        .db
        .lock()
        .unwrap()
        .invalidate_asset_thumbnail(&asset_id);
    true
}

#[tauri::command]
pub fn thumbnail_mark_error(state: State<AppState>, asset_id: String) -> bool {
    let p = thumbnail_cache_path(&state.data_dir, &asset_id);
    remove_thumbnail_files(&p);
    state
        .db
        .lock()
        .unwrap()
        .update_asset_thumbnail(&asset_id, "", "error", 0, false, "");
    true
}
