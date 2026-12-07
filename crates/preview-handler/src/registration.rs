use std::path::Path;

use windows::core::{w, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HMODULE, WIN32_ERROR};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_WOW64_64KEY, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

use crate::log;

pub const CLSID: GUID = GUID::from_u128(0x0275_6A66_38A9_4249_916A_AC9B_ECA3_142D);
pub const APPID: GUID = GUID::from_u128(0xA5A1_077C_DE12_4EEA_A490_E3AC_B5B8_8BB9);
pub const IPREVIEW_IID: GUID = GUID::from_u128(0x8895_B1C6_B41F_4C1C_A562_0D56_4250_836F);
pub const DISPLAY_NAME: &str = "Nexus 3D Preview Handler";
pub const PROG_ID: &str = "NexusAssetManager.Nexus3DPreviewHandler";
pub const EXTENSIONS: &[&str] = &[".glb", ".gltf", ".obj", ".fbx", ".usdz", ".ply", ".stl"];
/// Bump when the on-disk handler contract changes. The app re-registers if this
/// is missing or older so a reinstall cannot leave Explorer on a blank DLL.
pub const HANDLER_GENERATION: u32 = 7;

const LEGACY_CLSID: &str = "{8895B1C6-B41F-4C1C-A562-0D564250409F}";
const LEGACY_SHELLEX: &[&str] = &[
    "{8895B1C6-B41F-4C1C-A562-0D564250409F}",
    "{8E431E6F-0BFF-4843-BE54-5DBC106D8FA0}",
];

pub fn guid_braces(g: GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

fn dll_path() -> Result<String, HRESULT> {
    unsafe {
        let mut module = HMODULE::default();
        let addr = dll_path as *const ();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(addr as *const u16),
            &mut module,
        )
        .map_err(|e| e.code())?;
        let mut buf = [0u16; 520];
        let n = GetModuleFileNameW(module, &mut buf);
        if n == 0 {
            return Err(windows::Win32::Foundation::E_FAIL);
        }
        Ok(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_sz(key: HKEY, name: PCWSTR, value: &str) {
    let wide = to_wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let _ = unsafe { RegSetValueExW(key, name, 0, REG_SZ, Some(bytes)) };
}

fn set_expand_sz(key: HKEY, name: PCWSTR, value: &str) {
    let wide = to_wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let _ = unsafe { RegSetValueExW(key, name, 0, REG_EXPAND_SZ, Some(bytes)) };
}

fn set_dword(key: HKEY, name: PCWSTR, value: u32) {
    let bytes = value.to_le_bytes();
    let _ = unsafe { RegSetValueExW(key, name, 0, REG_DWORD, Some(&bytes)) };
}

fn create_key(root: HKEY, path: &str) -> Result<HKEY, WIN32_ERROR> {
    let wide = to_wide(path);
    let mut key = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        )
    };
    if err == ERROR_SUCCESS {
        Ok(key)
    } else {
        Err(err)
    }
}

fn open_key(root: HKEY, path: &str, write: bool) -> Option<HKEY> {
    let wide = to_wide(path);
    let mut key = HKEY::default();
    let access = if write {
        KEY_READ | KEY_WRITE | KEY_WOW64_64KEY
    } else {
        KEY_READ | KEY_WOW64_64KEY
    };
    let err = unsafe { RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), 0, access, &mut key) };
    if err == ERROR_SUCCESS {
        Some(key)
    } else {
        None
    }
}

fn close(key: HKEY) {
    unsafe {
        let _ = RegCloseKey(key);
    }
}

fn try_delete_value(key: HKEY, name: PCWSTR) {
    unsafe {
        let _ = RegDeleteValueW(key, name);
    }
}

fn try_delete_tree(root: HKEY, path: &str) {
    let wide = to_wide(path);
    unsafe {
        let _ = RegDeleteTreeW(root, PCWSTR(wide.as_ptr()));
    }
}

fn query_default_string(root: HKEY, path: &str) -> Option<String> {
    let key = open_key(root, path, false)?;
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    unsafe {
        let _ = RegQueryValueExW(
            key,
            PCWSTR::null(),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
    }
    if size == 0 {
        close(key);
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let err = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR::null(),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    };
    close(key);
    if err != ERROR_SUCCESS {
        return None;
    }
    let u16s =
        unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2) };
    let len = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    Some(String::from_utf16_lossy(&u16s[..len]))
}

pub fn register() -> windows::core::Result<()> {
    let dll = dll_path().map_err(windows::core::Error::from)?;
    let clsid = guid_braces(CLSID);
    let appid = guid_braces(APPID);
    let iid = guid_braces(IPREVIEW_IID);
    log::write(&format!("DllRegisterServer {dll}"));

    write_clsid_keys(HKEY_CLASSES_ROOT, &format!(r"CLSID\{clsid}"), &dll, &appid);
    write_clsid_keys(
        HKEY_LOCAL_MACHINE,
        &format!(r"SOFTWARE\Classes\CLSID\{clsid}"),
        &dll,
        &appid,
    );
    write_clsid_keys(
        HKEY_CURRENT_USER,
        &format!(r"Software\Classes\CLSID\{clsid}"),
        &dll,
        &appid,
    );
    let prog = format!(r"CLSID\{clsid}\ProgID");
    if let Ok(key) = create_key(HKEY_CLASSES_ROOT, &prog) {
        set_sz(key, PCWSTR::null(), PROG_ID);
        close(key);
    }
    if let Ok(key) = create_key(HKEY_CLASSES_ROOT, PROG_ID) {
        set_sz(key, PCWSTR::null(), DISPLAY_NAME);
        close(key);
    }
    let prog_clsid = format!(r"{PROG_ID}\CLSID");
    if let Ok(key) = create_key(HKEY_CLASSES_ROOT, &prog_clsid) {
        set_sz(key, PCWSTR::null(), &clsid);
        close(key);
    }

    merge_low_risk(true);

    let app_path = format!(r"AppID\{appid}");
    if let Ok(key) = create_key(HKEY_CLASSES_ROOT, &app_path) {
        set_sz(key, PCWSTR::null(), DISPLAY_NAME);
        set_expand_sz(
            key,
            w!("DllSurrogate"),
            r"%SystemRoot%\system32\prevhost.exe",
        );
        close(key);
    }
    if let Ok(key) = create_key(
        HKEY_LOCAL_MACHINE,
        &format!(r"SOFTWARE\Classes\AppID\{appid}"),
    ) {
        set_sz(key, PCWSTR::null(), DISPLAY_NAME);
        set_expand_sz(
            key,
            w!("DllSurrogate"),
            r"%SystemRoot%\system32\prevhost.exe",
        );
        close(key);
    }

    if let Ok(key) = create_key(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\PreviewHandlers",
    ) {
        let clsid_w = to_wide(&clsid);
        set_sz(key, PCWSTR(clsid_w.as_ptr()), DISPLAY_NAME);
        try_delete_value(key, w!("NexusAssetManager.Preview"));
        close(key);
    }

    for ext in EXTENSIONS {
        associate_extension(ext, &clsid, &iid);
    }

    if let Ok(key) = create_key(HKEY_LOCAL_MACHINE, r"SOFTWARE\NexusAssetManager") {
        let install = Path::new(&dll)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(dll.clone());
        set_sz(key, w!("InstallPath"), &install);
        set_sz(key, w!("PreviewHandlerClsid"), &clsid);
        set_sz(key, w!("PreviewHandlerPath"), &dll);
        set_dword(key, w!("PreviewHandlerGeneration"), HANDLER_GENERATION);
        close(key);
    }

    cleanup_legacy();
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

pub fn unregister() -> windows::core::Result<()> {
    let clsid = guid_braces(CLSID);
    let appid = guid_braces(APPID);
    let iid = guid_braces(IPREVIEW_IID);

    for ext in EXTENSIONS {
        disassociate_extension(ext, &clsid, &iid);
    }

    if let Some(key) = open_key(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\PreviewHandlers",
        true,
    ) {
        let clsid_w = to_wide(&clsid);
        try_delete_value(key, PCWSTR(clsid_w.as_ptr()));
        let lower = clsid.to_ascii_lowercase();
        let lower_w = to_wide(&lower);
        try_delete_value(key, PCWSTR(lower_w.as_ptr()));
        try_delete_value(key, w!("NexusAssetManager.Preview"));
        close(key);
    }

    try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"AppID\{appid}"));
    try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"CLSID\{clsid}"));
    try_delete_tree(
        HKEY_LOCAL_MACHINE,
        &format!(r"SOFTWARE\Classes\CLSID\{clsid}"),
    );
    try_delete_tree(
        HKEY_LOCAL_MACHINE,
        &format!(r"SOFTWARE\Classes\AppID\{appid}"),
    );
    try_delete_tree(
        HKEY_CURRENT_USER,
        &format!(r"Software\Classes\CLSID\{clsid}"),
    );
    try_delete_tree(
        HKEY_CURRENT_USER,
        &format!(r"Software\Classes\AppID\{appid}"),
    );
    try_delete_tree(HKEY_CLASSES_ROOT, PROG_ID);
    merge_low_risk(false);
    cleanup_legacy();
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

fn write_clsid_keys(root: HKEY, clsid_path: &str, dll: &str, appid: &str) {
    if let Ok(key) = create_key(root, clsid_path) {
        set_sz(key, PCWSTR::null(), DISPLAY_NAME);
        set_sz(key, w!("DisplayName"), DISPLAY_NAME);
        set_sz(key, w!("AppID"), appid);
        set_dword(key, w!("DisableLowILProcessIsolation"), 1);
        set_dword(key, w!("HandlerGeneration"), HANDLER_GENERATION);
        set_sz(key, w!("HandlerPath"), dll);
        close(key);
    }
    if let Ok(key) = create_key(root, &format!(r"{clsid_path}\InprocServer32")) {
        set_sz(key, PCWSTR::null(), dll);
        set_sz(key, w!("ThreadingModel"), "Apartment");
        close(key);
    }
}

fn associate_extension(ext: &str, clsid: &str, iid: &str) {
    let path = format!(r"{ext}\shellex\{iid}");
    if let Ok(key) = create_key(HKEY_CLASSES_ROOT, &path) {
        set_sz(key, PCWSTR::null(), clsid);
        close(key);
    }
    if let Some(prog_id) = query_default_string(HKEY_CLASSES_ROOT, ext) {
        if is_progid(&prog_id) {
            let path = format!(r"{prog_id}\shellex\{iid}");
            if let Ok(key) = create_key(HKEY_CLASSES_ROOT, &path) {
                set_sz(key, PCWSTR::null(), clsid);
                close(key);
            }
        }
    }
}

fn disassociate_extension(ext: &str, clsid: &str, iid: &str) {
    remove_if_ours(&format!(r"{ext}\shellex\{iid}"), clsid);
    let prog_id = query_default_string(HKEY_CLASSES_ROOT, ext);
    if let Some(ref prog_id) = prog_id {
        remove_if_ours(&format!(r"{prog_id}\shellex\{iid}"), clsid);
    }
    for legacy in LEGACY_SHELLEX {
        try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"{ext}\shellex\{legacy}"));
        if let Some(ref prog_id) = prog_id {
            try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"{prog_id}\shellex\{legacy}"));
        }
    }
}

fn is_progid(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.contains('\\') && !t.contains('/') && !t.starts_with('.')
}

fn remove_if_ours(path: &str, clsid: &str) {
    if let Some(val) = query_default_string(HKEY_CLASSES_ROOT, path) {
        if val.eq_ignore_ascii_case(clsid) {
            try_delete_tree(HKEY_CLASSES_ROOT, path);
        }
    }
}

fn cleanup_legacy() {
    try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"CLSID\{LEGACY_CLSID}"));
    try_delete_tree(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\PreviewHandlers\NexusAssetManager.Preview",
    );
    for ext in EXTENSIONS {
        for legacy in LEGACY_SHELLEX {
            try_delete_tree(HKEY_CLASSES_ROOT, &format!(r"{ext}\shellex\{legacy}"));
        }
    }
}

fn merge_low_risk(add: bool) {
    merge_low_risk_on(HKEY_CURRENT_USER, add);
    merge_low_risk_on(HKEY_LOCAL_MACHINE, add);
}

fn merge_low_risk_on(hive: HKEY, add: bool) {
    let Ok(key) = create_key(
        hive,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Associations",
    ) else {
        return;
    };
    let current = query_named_string(key, w!("LowRiskFileTypes")).unwrap_or_default();
    let mut set: Vec<String> = current
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    for ext in EXTENSIONS {
        if add {
            if !set.iter().any(|s| s.eq_ignore_ascii_case(ext)) {
                set.push((*ext).to_string());
            }
        } else {
            set.retain(|s| !s.eq_ignore_ascii_case(ext));
        }
    }
    if set.is_empty() {
        try_delete_value(key, w!("LowRiskFileTypes"));
    } else {
        let value = format!("{};", set.join(";"));
        set_sz(key, w!("LowRiskFileTypes"), &value);
    }
    close(key);
}

fn query_named_string(key: HKEY, name: PCWSTR) -> Option<String> {
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    unsafe {
        let _ = RegQueryValueExW(key, name, None, Some(&mut ty), None, Some(&mut size));
    }
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let err = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let u16s =
        unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2) };
    let len = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    Some(String::from_utf16_lossy(&u16s[..len]))
}
