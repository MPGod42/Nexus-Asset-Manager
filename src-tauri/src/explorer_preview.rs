//! Per-user Explorer preview associations.
//!
//! Explorer has one preview handler slot per extension.  This module owns the
//! user-level part of that slot so settings can change it without reinstalling
//! or rebuilding the COM DLL.

const PREVIEW_IID: &str = "{8895B1C6-B41F-4C1C-A562-0D564250836F}";
const CLSID: &str = "{02756A66-38A9-4249-916A-AC9BECA3142D}";
const BACKUP_ROOT: &str = r"Software\NexusAssetManager\ExplorerPreview\Backups";
const SUPPORTED_EXTENSIONS: &[&str] = &[
    ".glb", ".gltf", ".obj", ".fbx", ".usdz", ".ply", ".stl",
    ".txt", ".md", ".json", ".yaml", ".yml", ".xml", ".csv", ".tsv",
    ".js", ".ts", ".tsx", ".jsx", ".py", ".c", ".cpp", ".h", ".hpp",
    ".cs", ".rs", ".go", ".html", ".css", ".scss", ".glsl", ".hlsl",
    ".shader", ".env", ".ini", ".toml", ".log", ".sql", ".bat", ".sh", ".ps1",
    ".png", ".jpg", ".jpeg", ".jpe", ".jfif", ".webp", ".bmp", ".tga",
    ".apng", ".pjpeg", ".pjp", ".gif", ".svg", ".dib", ".ico", ".avif", ".tiff", ".tif", ".hdr", ".exr", ".psd", ".heic", ".heif",
    ".pdf",
    ".mp4", ".webm", ".mov", ".mkv", ".avi", ".wmv", ".m4v", ".flv", ".ogv",
    ".mp3", ".wav", ".wave", ".ogg", ".oga", ".opus", ".flac", ".aac", ".m4a", ".aiff", ".aif", ".wma",
    ".ttf", ".otf", ".woff", ".woff2",
];

#[derive(Clone, Debug, serde::Serialize)]
pub struct PreviewExtensionState {
    pub extension: String,
    pub enabled: bool,
    #[serde(rename = "explorerSupported")]
    pub explorer_supported: bool,
}

pub fn get_states() -> Vec<PreviewExtensionState> {
    SUPPORTED_EXTENSIONS
        .iter()
        .map(|ext| PreviewExtensionState {
            extension: (*ext).to_string(),
            enabled: is_ours(ext),
            explorer_supported: true,
        })
        .collect()
}

pub fn set_enabled_extensions(requested: Vec<String>) -> Result<Vec<PreviewExtensionState>, String> {
    #[cfg(not(windows))]
    {
        let _ = requested;
        return Err("Explorer preview associations are only available on Windows".into());
    }
    #[cfg(windows)]
    {
        let desired: std::collections::HashSet<String> = requested
            .into_iter()
            .map(|e| normalize(&e))
            .filter(|e| SUPPORTED_EXTENSIONS.contains(&e.as_str()))
            .collect();

        for ext in SUPPORTED_EXTENSIONS {
            if desired.contains(*ext) { enable(ext)?; } else { disable(ext)?; }
        }
        notify_shell();
        Ok(get_states())
    }
}

fn normalize(ext: &str) -> String {
    let trimmed = ext.trim().to_ascii_lowercase();
    if trimmed.starts_with('.') { trimmed } else { format!(".{trimmed}") }
}

#[cfg(not(windows))]
fn is_ours(_ext: &str) -> bool { false }

#[cfg(windows)]
fn is_ours(ext: &str) -> bool {
    let path = format!(r"Software\Classes\{ext}\shellex\{PREVIEW_IID}");
    match query_default(windows::Win32::System::Registry::HKEY_CURRENT_USER, &path) {
        Some(value) => value.eq_ignore_ascii_case(CLSID),
        None => query_default(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, &path)
            .map(|value| value.eq_ignore_ascii_case(CLSID))
            .unwrap_or(false),
    }
}

#[cfg(windows)]
fn enable(ext: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let path = format!(r"Software\Classes\{ext}\shellex\{PREVIEW_IID}");
    if !is_ours(ext) {
        let backup = query_default(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, &path);
        if get_backup(ext).is_none() {
            // The installer owns the machine-level association.  An empty
            // backup means "leave Explorer unclaimed at user level" when the
            // user disables the feature.
            let value = backup.filter(|v| !v.eq_ignore_ascii_case(CLSID)).unwrap_or_default();
            set_backup(ext, &value)?;
        }
    }
    set_default(HKEY_CURRENT_USER, &path, CLSID)
}

#[cfg(windows)]
fn disable(ext: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let path = format!(r"Software\Classes\{ext}\shellex\{PREVIEW_IID}");
    let current_user = query_default(HKEY_CURRENT_USER, &path);
    if current_user.as_deref().map(|v| v.eq_ignore_ascii_case(CLSID)).unwrap_or(false) {
        delete_tree(HKEY_CURRENT_USER, &path)?;
        if let Some(previous) = get_backup(ext) { set_default(HKEY_CURRENT_USER, &path, &previous)?; }
    } else if current_user.is_none()
        && query_default(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, &path)
            .map(|v| v.eq_ignore_ascii_case(CLSID))
            .unwrap_or(false)
    {
        if get_backup(ext).is_none() { set_backup(ext, "")?; }
        set_default(HKEY_CURRENT_USER, &path, "")?;
    }
    Ok(())
}

#[cfg(windows)]
fn set_backup(ext: &str, value: &str) -> Result<(), String> {
    set_default(windows::Win32::System::Registry::HKEY_CURRENT_USER, &format!(r"{BACKUP_ROOT}\{ext}"), value)
}

#[cfg(windows)]
fn get_backup(ext: &str) -> Option<String> {
    query_default(windows::Win32::System::Registry::HKEY_CURRENT_USER, &format!(r"{BACKUP_ROOT}\{ext}"))
}

#[cfg(windows)]
fn set_default(root: windows::Win32::System::Registry::HKEY, path: &str, value: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyExW, RegSetValueExW, KEY_READ, KEY_WRITE, KEY_WOW64_64KEY, REG_OPTION_NON_VOLATILE, REG_SZ};
    let path_w = wide(path); let value_w = wide(value); let mut key = windows::Win32::System::Registry::HKEY::default();
    unsafe { if RegCreateKeyExW(root, PCWSTR(path_w.as_ptr()), 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY, None, &mut key, None) != ERROR_SUCCESS { return Err("Could not open the per-user Explorer registry key".into()); }
        let bytes = std::slice::from_raw_parts(value_w.as_ptr() as *const u8, value_w.len() * 2);
        let result = if RegSetValueExW(key, PCWSTR::null(), 0, REG_SZ, Some(bytes)) == ERROR_SUCCESS { Ok(()) } else { Err("Could not write the Explorer preview association".into()) }; let _ = RegCloseKey(key); result }
}

#[cfg(windows)]
fn query_default(root: windows::Win32::System::Registry::HKEY, path: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, RegQueryValueExW, KEY_READ, KEY_WOW64_64KEY, REG_VALUE_TYPE};
    let path_w = wide(path); unsafe { let mut key = windows::Win32::System::Registry::HKEY::default(); if RegOpenKeyExW(root, PCWSTR(path_w.as_ptr()), 0, KEY_READ | KEY_WOW64_64KEY, &mut key) != ERROR_SUCCESS { return None; }
        let mut ty = REG_VALUE_TYPE::default(); let mut size = 0u32; let _ = RegQueryValueExW(key, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut size)); if size == 0 { let _ = RegCloseKey(key); return None; }
        let mut buf = vec![0u8; size as usize]; let ok = RegQueryValueExW(key, PCWSTR::null(), None, Some(&mut ty), Some(buf.as_mut_ptr()), Some(&mut size)) == ERROR_SUCCESS; let _ = RegCloseKey(key); if !ok { return None; }
        let chars = std::slice::from_raw_parts(buf.as_ptr() as *const u16, size as usize / 2); let end = chars.iter().position(|c| *c == 0).unwrap_or(chars.len()); Some(String::from_utf16_lossy(&chars[..end])) }
}

#[cfg(windows)]
fn delete_tree(root: windows::Win32::System::Registry::HKEY, path: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::RegDeleteTreeW;
    let path_w = wide(path); unsafe { if RegDeleteTreeW(root, PCWSTR(path_w.as_ptr())) == ERROR_SUCCESS { Ok(()) } else { Err("Could not clear the Explorer preview association".into()) } }
}

#[cfg(windows)]
fn notify_shell() { use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST}; unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); } }

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() }
