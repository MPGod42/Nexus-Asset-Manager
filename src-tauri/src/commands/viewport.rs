use tauri::WebviewWindow;

use crate::viewport3d::{self, ViewportStatsDto};

#[tauri::command]
pub fn viewport3d_attach(window: WebviewWindow) -> Result<bool, String> {
    viewport3d::attach(window)
}

#[tauri::command]
pub fn viewport3d_detach(window: WebviewWindow) -> Result<bool, String> {
    viewport3d::detach(window)
}

#[tauri::command]
pub fn viewport3d_set_bounds(
    window: WebviewWindow,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Result<bool, String> {
    viewport3d::set_bounds(window, x, y, w, h)
}

#[tauri::command]
pub async fn viewport3d_load(
    window: WebviewWindow,
    path: String,
) -> Result<ViewportStatsDto, String> {
    viewport3d::load_path(window, path).await
}

#[tauri::command]
pub fn viewport3d_set_shading(window: WebviewWindow, mode: String) -> Result<bool, String> {
    viewport3d::set_shading(window, mode)
}

#[tauri::command]
pub fn viewport3d_set_lighting(window: WebviewWindow, preset: String) -> Result<bool, String> {
    viewport3d::set_lighting(window, preset)
}

#[tauri::command]
pub fn viewport3d_set_grid(window: WebviewWindow, show: bool) -> Result<bool, String> {
    viewport3d::set_grid(window, show)
}

#[tauri::command]
pub fn viewport3d_set_auto_rotate(window: WebviewWindow, enabled: bool) -> Result<bool, String> {
    viewport3d::set_auto_rotate(window, enabled)
}

#[tauri::command]
pub fn viewport3d_reset_camera(window: WebviewWindow) -> Result<bool, String> {
    viewport3d::reset_camera(window)
}

#[tauri::command]
pub fn viewport3d_snapshot() -> Result<String, String> {
    viewport3d::snapshot_png_data_url()
}
