use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 256 * 1024;
const DEDUP_WINDOW_SECS: u64 = 15;

struct DedupState {
    last: String,
    last_written: Option<Instant>,
    suppressed: u64,
}

static STATE: Mutex<DedupState> = Mutex::new(DedupState {
    last: String::new(),
    last_written: None,
    suppressed: 0,
});

pub fn write(message: &str) {
    eprintln!("[nexus-vk] {message}");
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if guard.last == message {
        if let Some(prev) = guard.last_written {
            if now.duration_since(prev).as_secs() < DEDUP_WINDOW_SECS {
                guard.suppressed = guard.suppressed.saturating_add(1);
                return;
            }
        }
    }
    let suppressed = guard.suppressed;
    guard.suppressed = 0;
    guard.last.clear();
    guard.last.push_str(message);
    guard.last_written = Some(now);
    drop(guard);

    let path = std::env::temp_dir().join("NexusVk.log");
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();

    let mut payload = String::new();
    if suppressed > 0 {
        payload.push_str(&format!(
            "{secs} [pid={pid}] (suppressed {suppressed} repeated log line(s))\n"
        ));
    }
    payload.push_str(&format!("{secs} [pid={pid}] {message}\n"));

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len().saturating_add(payload.len() as u64) > MAX_LOG_BYTES {
            rotate_once(&path);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(payload.as_bytes());
    }
}

fn rotate_once(path: &Path) {
    let backup = path.with_extension("1.log");
    let _ = fs::remove_file(&backup);
    if fs::rename(path, &backup).is_err() {
        if let Ok(file) = OpenOptions::new().write(true).truncate(true).open(path) {
            let _ = file.set_len(0);
        }
    }
}
