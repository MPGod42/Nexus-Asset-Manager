use crate::preview_policy::{get_allow_internet_previews, set_allow_internet_previews};
use crate::explorer_preview::{get_states, set_enabled_extensions, PreviewExtensionState};

#[tauri::command]
pub fn explorer_preview_get_allow_internet() -> bool {
    get_allow_internet_previews()
}

#[tauri::command]
pub fn explorer_preview_set_allow_internet(enabled: bool) -> bool {
    set_allow_internet_previews(enabled)
}

#[tauri::command]
pub fn explorer_preview_get_extensions() -> Vec<PreviewExtensionState> {
    get_states()
}

#[tauri::command]
pub fn explorer_preview_set_extensions(enabled_extensions: Vec<String>) -> Result<Vec<PreviewExtensionState>, String> {
    set_enabled_extensions(enabled_extensions)
}
