mod ai;
mod commands;
mod database;
mod drag;
mod explorer_preview;
mod hasher;
mod installer_smoke;
mod jobs;
mod media;
mod mime;
mod paths;
mod preview_handler;
mod preview_policy;
mod protocol;
mod scanner;
mod sync;
mod viewport3d;
mod watcher;

use std::sync::{Arc, Mutex};
use tauri::Manager;

use commands::AppState;
use database::AssetDatabase;
use drag::init_drag_icons;
use paths::app_data_dir;
use preview_policy::apply_saved_preview_policy;
use sync::SyncEngine;

pub fn run() {
    installer_smoke::handle_cli();
    preview_handler::handle_cli();

    let data_dir = app_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    init_drag_icons(&data_dir);

    let db = AssetDatabase::open(&data_dir).expect("failed to open library.db");
    let db = Arc::new(Mutex::new(db));
    let sync = SyncEngine::new(data_dir.clone(), db.clone());
    let resource_placeholder = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let ai = Arc::new(crate::ai::manager::AIManager::new(
        data_dir.clone(),
        resource_placeholder,
    ));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("asset", |_ctx, request, responder| {
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(protocol::handle_asset_request(request));
            });
        })
        .manage(AppState {
            data_dir: data_dir.clone(),
            db,
            sync: sync.clone(),
            ai: ai.clone(),
        })
        .setup({
            let ai = ai.clone();
            let sync = sync.clone();
            let data_dir = data_dir.clone();
            move |app| {
                let resource_dir = app
                    .path()
                    .resource_dir()
                    .unwrap_or_else(|_| data_dir.clone());
                crate::jobs::set_resource_dir(resource_dir.clone());
                ai.set_resource_dir(resource_dir);
                crate::jobs::cache_media_tools();
                sync.set_app(app.handle().clone());
                // Startup reconciliation is triggered once the frontend requests
                // `library_get_initial_state` (after React event listeners are
                // mounted) so fast scans never emit `scan:complete` into the void.
                apply_saved_preview_policy();
                preview_handler::configure_explorer_preview_dev_url();
                preview_handler::ensure_registered();
                Ok(())
            }
        })
        .on_window_event({
            let ai = ai.clone();
            let sync = sync.clone();
            move |window, event| {
                if window.label() != "main" {
                    return;
                }
                match event {
                    tauri::WindowEvent::Destroyed => {
                        ai.unload_model();
                        sync.destroy();
                        crate::viewport3d::destroy();
                        preview_handler::clear_explorer_preview_dev_url();
                    }
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                        crate::viewport3d::reapply_placement();
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::toggle_devtools,
            commands::open_devtools,
            commands::app_get_data_path,
            commands::dialog_open_folder,
            commands::library_scan_folder,
            commands::library_check_folder_conflict,
            commands::library_resume_scan,
            commands::library_get_queue_stats,
            commands::library_get_sync_paused,
            commands::library_set_sync_paused,
            commands::library_cancel_scan,
            commands::library_watch_folder,
            commands::library_unwatch_folder,
            commands::library_remove_folder,
            commands::library_get_initial_state,
            commands::library_get_mounted_folders,
            commands::library_save_mounted_folders,
            commands::library_clear_database,
            commands::asset_start_drag,
            commands::asset_open_in_explorer,
            commands::asset_open_external,
            commands::asset_open_native,
            commands::asset_open_with,
            commands::asset_get_file_stats,
            commands::asset_rename,
            commands::asset_delete,
            commands::asset_save_metadata,
            commands::thumbnail_save,
            commands::thumbnail_generate_video,
            commands::thumbnail_generate_image,
            commands::thumbnail_generate_audio,
            commands::thumbnail_generate_model,
            commands::thumbnail_generate_model_angles,
            commands::viewport3d_attach,
            commands::viewport3d_detach,
            commands::viewport3d_set_bounds,
            commands::viewport3d_load,
            commands::viewport3d_set_shading,
            commands::viewport3d_set_lighting,
            commands::viewport3d_set_grid,
            commands::viewport3d_set_auto_rotate,
            commands::viewport3d_reset_camera,
            commands::viewport3d_snapshot,
            commands::thumbnail_invalidate,
            commands::thumbnail_mark_error,
            commands::media_get_playable_url,
            commands::media_get_preview_image_url,
            commands::explorer_preview_get_allow_internet,
            commands::explorer_preview_set_allow_internet,
            commands::explorer_preview_get_extensions,
            commands::explorer_preview_set_extensions,
            commands::ai_get_model_status,
            commands::ai_start_download,
            commands::ai_cancel_download,
            commands::ai_delete_model,
            commands::ai_set_model,
            commands::ai_get_available_models,
            commands::ai_get_system_stats,
            commands::ai_load_model,
            commands::ai_unload_model,
            commands::ai_infer_vision,
            commands::ai_get_error_log,
            commands::ai_clear_error_log,
            commands::ai_open_models_directory,
            commands::ai_add_custom_model,
            commands::ai_remove_custom_model,
            commands::ai_validate_model_repo,
            commands::ai_search_hf_models,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nexus Asset Manager");
}
