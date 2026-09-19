//! Process-wide job isolation for heavy host work.
//!
//! ffmpeg and mesh CPU/GPU work share the Tauri process with the webview. This
//! module serializes those jobs, caps ffmpeg's CPU, and lowers its priority so
//! the UI thread is not starved. Commands should call into here from
//! `spawn_blocking`, never from the webview thread.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use once_cell::sync::Lazy;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

static FFMPEG: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));
pub static GPU_WORK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));
static PREVIEW_ACTIVE: AtomicBool = AtomicBool::new(false);
static RESOURCE_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static FFMPEG_PATH: OnceLock<PathBuf> = OnceLock::new();
static FFPROBE_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn set_preview_active(active: bool) {
    PREVIEW_ACTIVE.store(active, Ordering::SeqCst);
}

pub fn is_preview_active() -> bool {
    PREVIEW_ACTIVE.load(Ordering::SeqCst)
}

pub fn set_resource_dir(dir: PathBuf) {
    *RESOURCE_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

/// Scan/discovery threads yield to the webview and to a live mesh preview.
pub fn lower_current_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

pub fn with_ffmpeg<T>(f: impl FnOnce() -> T) -> T {
    let _guard = FFMPEG.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

pub fn with_gpu<T>(f: impl FnOnce() -> T) -> T {
    let _guard = GPU_WORK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

pub fn try_gpu() -> Option<std::sync::MutexGuard<'static, ()>> {
    GPU_WORK.try_lock().ok()
}

fn tool_exe(stem: &str) -> &'static str {
    match (cfg!(windows), stem == "ffprobe") {
        (true, true) => "ffprobe.exe",
        (true, false) => "ffmpeg.exe",
        (false, true) => "ffprobe",
        (false, false) => "ffmpeg",
    }
}

fn candidate_ffmpeg_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(lock) = RESOURCE_DIR.lock() {
        if let Some(r) = lock.as_ref() {
            dirs.push(r.join("ffmpeg"));
            dirs.push(r.clone());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("ffmpeg"));
            dirs.push(parent.to_path_buf());
            let mut cur = Some(parent);
            for _ in 0..6 {
                let Some(p) = cur else { break };
                dirs.push(p.join("vendor").join("ffmpeg"));
                cur = p.parent();
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("vendor").join("ffmpeg"));
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.join("vendor").join("ffmpeg"));
        }
    }
    dirs.push(crate::paths::app_data_dir().join("ffmpeg"));
    dirs
}

fn find_tool(stem: &str) -> Option<PathBuf> {
    let exe = tool_exe(stem);
    for dir in candidate_ffmpeg_dirs() {
        let p = dir.join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn cached_tool(stem: &str) -> PathBuf {
    let slot = match stem {
        "ffprobe" => &FFPROBE_PATH,
        _ => &FFMPEG_PATH,
    };
    if let Some(p) = slot.get() {
        return p.clone();
    }
    if let Some(p) = find_tool(stem) {
        let _ = slot.set(p.clone());
        return p;
    }
    PathBuf::from(tool_exe(stem))
}

/// Remember ffmpeg/ffprobe paths from vendor or the bundled resources.
pub fn cache_media_tools() {
    if let Some(p) = find_tool("ffmpeg") {
        let _ = FFMPEG_PATH.set(p);
    }
    if let Some(p) = find_tool("ffprobe") {
        let _ = FFPROBE_PATH.set(p);
    }
}

pub fn media_command(name: &str) -> Command {
    let bin = if name == "ffmpeg" || name == "ffprobe" {
        cached_tool(name)
    } else {
        PathBuf::from(name)
    };
    let mut c = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    c.stdin(Stdio::null());
    c
}

/// Run ffmpeg with a hidden window, low process priority, and a hard thread cap
/// so a transcode cannot eat every core the webview needs.
pub fn run_ffmpeg(args: &[&str]) -> bool {
    let mut c = media_command("ffmpeg");
    c.arg("-hide_banner")
        .arg("-nostdin")
        .arg("-threads")
        .arg("2")
        .arg("-filter_threads")
        .arg("1")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c.status().map(|s| s.success()).unwrap_or(false)
}

pub fn run_tool(name: &str, args: &[&str]) -> Option<Output> {
    let mut c = media_command(name);
    c.args(args);
    c.output().ok()
}
