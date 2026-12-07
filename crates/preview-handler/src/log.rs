use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;

/// Hard per-file size cap (256 KiB). With at most one rotated backup (`.1.log`),
/// total Explorer preview log usage on disk is strictly bounded to <= 512 KiB.
const MAX_LOG_BYTES: u64 = 256 * 1024;
/// Suppress identical consecutive lines repeated within this window so a tight
/// failure loop can never hammer the disk.
const DEDUP_WINDOW_SECS: u64 = 30;

struct DedupState {
    last_message: String,
    last_written: Option<Instant>,
    suppressed: u64,
}

static STATE: Lazy<Mutex<DedupState>> = Lazy::new(|| {
    Mutex::new(DedupState {
        last_message: String::new(),
        last_written: None,
        suppressed: 0,
    })
});

pub fn write(message: &str) {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();

    if guard.last_message == message {
        if let Some(prev) = guard.last_written {
            if now.duration_since(prev).as_secs() < DEDUP_WINDOW_SECS {
                guard.suppressed = guard.suppressed.saturating_add(1);
                return;
            }
        }
    }

    let suppressed_line = if guard.suppressed > 0 {
        let count = guard.suppressed;
        guard.suppressed = 0;
        Some(format_line(&format!(
            "(suppressed {count} repeated log line(s))"
        )))
    } else {
        None
    };

    guard.last_message.clear();
    guard.last_message.push_str(message);
    guard.last_written = Some(now);
    drop(guard);

    let line = format_line(message);
    if let Some(path) = resolve_log_path() {
        append_bounded(&path, suppressed_line.as_deref(), &line);
    }
}

pub fn write_hresult(context: &str, hr: i32) {
    write(&format!("{context} (HRESULT=0x{:08X})", hr as u32));
}

fn format_line(message: &str) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();
    let tid = current_thread_id();
    format!("{secs} [pid={pid} tid={tid}] {message}\n")
}

fn current_thread_id() -> u32 {
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

fn resolve_log_path() -> Option<PathBuf> {
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let primary = base
            .join("NexusAssetManager")
            .join("logs")
            .join("preview-handler.log");
        if ensure_writable_parent(&primary) {
            return Some(primary);
        }
    }
    let fallback = std::env::temp_dir().join("Nexus3DPreviewHandler.log");
    if ensure_writable_parent(&fallback) {
        return Some(fallback);
    }
    None
}

fn ensure_writable_parent(path: &Path) -> bool {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent).is_ok(),
        None => true,
    }
}

fn append_bounded(path: &Path, prefix: Option<&str>, line: &str) {
    let incoming = prefix.map(|s| s.len()).unwrap_or(0) + line.len();
    if let Ok(meta) = fs::metadata(path) {
        if meta.len().saturating_add(incoming as u64) > MAX_LOG_BYTES {
            rotate_once(path);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        if let Some(p) = prefix {
            let _ = file.write_all(p.as_bytes());
        }
        let _ = file.write_all(line.as_bytes());
    }
}

fn rotate_once(path: &Path) {
    let backup = path.with_extension("1.log");
    let _ = fs::remove_file(&backup);
    if fs::rename(path, &backup).is_err() {
        // Another process may hold the handle open; truncate in place so the
        // file still cannot grow past MAX_LOG_BYTES.
        if let Ok(file) = OpenOptions::new().write(true).truncate(true).open(path) {
            let _ = file.set_len(0);
        }
    }
}
