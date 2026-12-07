//! Register the Explorer preview COM DLL by calling its own DllRegisterServer.
//! Replaces install-preview-handler.ps1.

use std::path::{Path, PathBuf};

const CLSID: &str = "{02756A66-38A9-4249-916A-AC9BECA3142D}";
/// Keep in sync with `crates/preview-handler/src/registration.rs`.
const HANDLER_GENERATION: u32 = 7;

pub fn handle_cli() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--register-preview-handler") {
        match register_now() {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("preview handler register failed: {e}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().any(|a| a == "--unregister-preview-handler") {
        match unregister_now() {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("preview handler unregister failed: {e}");
                std::process::exit(1);
            }
        }
    }
    false
}

pub fn ensure_registered() {
    #[cfg(windows)]
    {
        if is_registered() {
            return;
        }
        match register_now() {
            Ok(()) => {}
            Err(e) if e.contains("access") || e.contains("ACCESS") || e.contains("5") => {
                let _ = elevate("--register-preview-handler");
            }
            Err(_) => {
                let _ = elevate("--register-preview-handler");
            }
        }
    }
}

pub fn clear_explorer_preview_dev_url() {
    let path = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("explorer-preview-dev.url");
    let _ = std::fs::remove_file(path);
}

pub fn configure_explorer_preview_dev_url() {
    let path = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("explorer-preview-dev.url");
    #[cfg(debug_assertions)]
    {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, "http://localhost:5173");
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = std::fs::remove_file(path);
    }
}

fn find_dll() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("Nexus3DPreviewHandler.dll"));
            candidates.push(dir.join("nexus3d_preview_handler.dll"));
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    candidates.push(manifest.join("resources").join("Nexus3DPreviewHandler.dll"));
    candidates.push(
        manifest
            .join("..")
            .join("target")
            .join("release")
            .join("nexus3d_preview_handler.dll"),
    );
    candidates.push(
        manifest
            .join("..")
            .join("target")
            .join("debug")
            .join("nexus3d_preview_handler.dll"),
    );
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("src-tauri")
                .join("resources")
                .join("Nexus3DPreviewHandler.dll"),
        );
        candidates.push(
            cwd.join("target")
                .join("release")
                .join("nexus3d_preview_handler.dll"),
        );
        candidates.push(
            cwd.join("target")
                .join("debug")
                .join("nexus3d_preview_handler.dll"),
        );
    }
    candidates.into_iter().find(|p| {
        std::fs::metadata(p)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false)
    })
}

fn paths_match(a: &Path, b: &str) -> bool {
    let a = a.to_string_lossy();
    a.eq_ignore_ascii_case(b.trim().trim_matches('"'))
}

#[cfg(windows)]
fn is_registered() -> bool {
    let Some(dll) = find_dll() else {
        return false;
    };
    let inproc = registered_inproc_path();
    let Some(inproc) = inproc else {
        return false;
    };
    if !paths_match(&dll, &inproc) {
        return false;
    }
    query_clsid_dword("DisableLowILProcessIsolation") == Some(1)
        && query_clsid_dword("HandlerGeneration").unwrap_or(0) >= HANDLER_GENERATION
}

#[cfg(windows)]
fn registered_inproc_path() -> Option<String> {
    query_clsid_inproc(windows::Win32::System::Registry::HKEY_CURRENT_USER)
        .or_else(|| query_clsid_inproc(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE))
}

#[cfg(windows)]
fn clsid_key(hive: windows::Win32::System::Registry::HKEY) -> String {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    if hive == HKEY_CURRENT_USER {
        format!(r"Software\Classes\CLSID\{CLSID}")
    } else if hive == HKEY_LOCAL_MACHINE {
        format!(r"SOFTWARE\Classes\CLSID\{CLSID}")
    } else {
        format!(r"CLSID\{CLSID}")
    }
}

#[cfg(windows)]
fn query_clsid_inproc(hive: windows::Win32::System::Registry::HKEY) -> Option<String> {
    query_reg_sz(hive, &format!(r"{}\InprocServer32", clsid_key(hive)), "")
}

#[cfg(windows)]
fn query_clsid_dword(name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    query_reg_dword(HKEY_CURRENT_USER, &clsid_key(HKEY_CURRENT_USER), name)
        .or_else(|| query_reg_dword(HKEY_LOCAL_MACHINE, &clsid_key(HKEY_LOCAL_MACHINE), name))
}

#[cfg(windows)]
fn query_reg_sz(
    hive: windows::Win32::System::Registry::HKEY,
    path: &str,
    name: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, KEY_WOW64_64KEY,
        REG_VALUE_TYPE,
    };
    let path_w = to_wide(path);
    let name_w = if name.is_empty() {
        vec![0u16]
    } else {
        to_wide(name)
    };
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            hive,
            PCWSTR(path_w.as_ptr()),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
        .is_err()
        {
            return None;
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let name_ptr = if name.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(name_w.as_ptr())
        };
        let _ = RegQueryValueExW(key, name_ptr, None, Some(&mut ty), None, Some(&mut size));
        if size == 0 {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let err = RegQueryValueExW(
            key,
            name_ptr,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if err.is_err() {
            return None;
        }
        let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2);
        let len = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        Some(String::from_utf16_lossy(&u16s[..len]))
    }
}

#[cfg(windows)]
fn query_reg_dword(
    hive: windows::Win32::System::Registry::HKEY,
    path: &str,
    name: &str,
) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, KEY_WOW64_64KEY, REG_DWORD,
        REG_VALUE_TYPE,
    };
    let path_w = to_wide(path);
    let name_w = to_wide(name);
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            hive,
            PCWSTR(path_w.as_ptr()),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
        .is_err()
        {
            return None;
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 4];
        let mut size = 4u32;
        let err = RegQueryValueExW(
            key,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if err.is_err() || ty != REG_DWORD || size < 4 {
            return None;
        }
        Some(u32::from_le_bytes(buf))
    }
}

#[cfg(not(windows))]
fn is_registered() -> bool {
    true
}

pub fn register_now() -> Result<(), String> {
    let dll = find_dll().ok_or("Nexus3DPreviewHandler.dll not found")?;
    stop_prevhost();
    call_dll_export(&dll, "DllRegisterServer")
}

pub fn unregister_now() -> Result<(), String> {
    let dll = find_dll().ok_or("Nexus3DPreviewHandler.dll not found")?;
    stop_prevhost();
    call_dll_export(&dll, "DllUnregisterServer")
}

fn stop_prevhost() {
    let mut cmd = std::process::Command::new("taskkill");
    cmd.args(["/F", "/IM", "prevhost.exe", "/T"]);
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let _ = cmd.status();
    std::thread::sleep(std::time::Duration::from_millis(400));
}

#[cfg(windows)]
fn call_dll_export(dll: &Path, name: &str) -> Result<(), String> {
    use std::ffi::CString;
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    let wide = to_wide(&dll.to_string_lossy());
    unsafe {
        let module = LoadLibraryW(PCWSTR(wide.as_ptr())).map_err(|e| e.to_string())?;
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let proc = GetProcAddress(module, PCSTR(cname.as_ptr() as *const u8));
        let Some(proc) = proc else {
            let _ = FreeLibrary(module);
            return Err(format!("{name} not exported by {}", dll.display()));
        };
        let func: unsafe extern "system" fn() -> i32 = std::mem::transmute(proc);
        let hr = func();
        let _ = FreeLibrary(module);
        if hr >= 0 {
            Ok(())
        } else {
            Err(format!("{name} failed with HRESULT 0x{hr:08X}"))
        }
    }
}

#[cfg(not(windows))]
fn call_dll_export(_dll: &Path, _name: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn elevate(flag: &str) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_w = to_wide(&exe.to_string_lossy());
    let args_w = to_wide(flag);
    unsafe {
        let rc = ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(args_w.as_ptr()),
            None,
            SW_HIDE,
        );
        if rc.0 as usize <= 32 {
            return Err(format!("elevation failed ({})", rc.0 as usize));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
