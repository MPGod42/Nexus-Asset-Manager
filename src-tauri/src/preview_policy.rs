//! Windows Explorer preview MOTW / Internet-zone policy.

const SHELL_PREVIEW_VALUE: &str = "180F";
const ZONE3_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings\Zones\3";
const ASSOCIATIONS_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Associations";
const APP_POLICY_PATH: &str = r"Software\NexusAssetManager";
const PREF_VALUE: &str = "AllowInternetPreviews";
const PREVIEW_EXTENSIONS: &[&str] = &[".glb", ".gltf", ".obj", ".fbx", ".usdz", ".ply", ".stl"];

pub fn get_allow_internet_previews() -> bool {
    #[cfg(not(windows))]
    {
        return false;
    }
    #[cfg(windows)]
    {
        if let Some(pref) = query_value(APP_POLICY_PATH, PREF_VALUE) {
            if pref == "1" || pref.eq_ignore_ascii_case("0x1") {
                return true;
            }
            if pref == "0" || pref.eq_ignore_ascii_case("0x0") {
                return false;
            }
        }
        parse_dword(query_value(ZONE3_PATH, SHELL_PREVIEW_VALUE)).unwrap_or(0) != 3
    }
}

pub fn set_allow_internet_previews(enabled: bool) -> bool {
    #[cfg(not(windows))]
    {
        let _ = enabled;
        return false;
    }
    #[cfg(windows)]
    {
        if !set_dword(APP_POLICY_PATH, PREF_VALUE, if enabled { 1 } else { 0 }) {
            return false;
        }
        let _ = set_dword(ZONE3_PATH, SHELL_PREVIEW_VALUE, if enabled { 0 } else { 3 });
        ensure_low_risk_file_types();
        true
    }
}

pub fn apply_saved_preview_policy() {
    #[cfg(windows)]
    {
        ensure_low_risk_file_types();
        match query_value(APP_POLICY_PATH, PREF_VALUE) {
            None => {
                let _ = set_allow_internet_previews(true);
            }
            Some(pref) if pref == "1" || pref.eq_ignore_ascii_case("0x1") => {
                let _ = set_allow_internet_previews(true);
            }
            _ => {}
        }
    }
}

#[cfg(windows)]
fn ensure_low_risk_file_types() {
    let current = query_value(ASSOCIATIONS_PATH, "LowRiskFileTypes").unwrap_or_default();
    let mut set: Vec<String> = current
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut changed = false;
    for ext in PREVIEW_EXTENSIONS {
        if !set.iter().any(|s| s.eq_ignore_ascii_case(ext)) {
            set.push((*ext).to_string());
            changed = true;
        }
    }
    if changed {
        let joined = format!("{};", set.join(";"));
        let _ = set_sz(ASSOCIATIONS_PATH, "LowRiskFileTypes", &joined);
    }
}

fn parse_dword(raw: Option<String>) -> Option<u32> {
    let raw = raw?;
    if raw.to_ascii_lowercase().starts_with("0x") {
        u32::from_str_radix(&raw[2..], 16).ok()
    } else {
        raw.parse().ok()
    }
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn open_or_create(subkey: &str) -> Option<windows::Win32::System::Registry::HKEY> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCreateKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE,
        REG_OPTION_NON_VOLATILE,
    };
    unsafe {
        let mut key = HKEY::default();
        let sub = to_wide(subkey);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        )
        .is_ok()
        {
            Some(key)
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn query_value(subkey: &str, name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        KEY_WOW64_64KEY, REG_DWORD, REG_VALUE_TYPE,
    };
    unsafe {
        let mut key = HKEY::default();
        let sub = to_wide(subkey);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
        .is_err()
        {
            return None;
        }
        let nm = to_wide(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let _ = RegQueryValueExW(
            key,
            PCWSTR(nm.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if size == 0 {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            key,
            PCWSTR(nm.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(key);
        if !ok {
            return None;
        }
        if ty == REG_DWORD && buf.len() >= 4 {
            let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            return Some(v.to_string());
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|c| *c != 0)
            .collect();
        Some(String::from_utf16_lossy(&u16s))
    }
}

#[cfg(windows)]
fn set_dword(subkey: &str, name: &str, value: u32) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegSetValueExW, REG_DWORD};
    let Some(key) = open_or_create(subkey) else {
        return false;
    };
    unsafe {
        let nm = to_wide(name);
        let bytes = value.to_le_bytes();
        let ok = RegSetValueExW(key, PCWSTR(nm.as_ptr()), 0, REG_DWORD, Some(&bytes)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

#[cfg(windows)]
fn set_sz(subkey: &str, name: &str, value: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegSetValueExW, REG_SZ};
    let Some(key) = open_or_create(subkey) else {
        return false;
    };
    unsafe {
        let nm = to_wide(name);
        let mut bytes: Vec<u8> = value.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        bytes.extend_from_slice(&[0, 0]);
        let ok = RegSetValueExW(key, PCWSTR(nm.as_ptr()), 0, REG_SZ, Some(&bytes)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}
