use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::database::AssetRecord;
use crate::mime::{category_for_ext, is_ignored_name};
use crate::paths::{generate_asset_id, normalize_asset_path};

#[derive(Debug, Clone)]
pub struct KnownDir {
    pub mtime: i64,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct ChangedDir {
    pub dir_path: String,
    pub mtime: i64,
}

#[derive(Debug, Clone)]
pub struct UsnInfo {
    pub journal_id: String,
    pub next_usn: String,
}

pub fn query_usn_journal(drive: &str) -> Option<UsnInfo> {
    #[cfg(windows)]
    {
        let drive = format!("{}:", drive.trim_end_matches(['/', '\\', ':']));
        let mut cmd = std::process::Command::new("fsutil");
        cmd.args(["usn", "queryjournal", &drive]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd.output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let journal = capture(&text, "Usn Journal ID")?;
        let next = capture(&text, "Next Usn")?;
        Some(UsnInfo {
            journal_id: journal.to_lowercase(),
            next_usn: next.to_lowercase(),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = drive;
        None
    }
}

#[cfg(windows)]
fn capture<'a>(text: &'a str, label: &str) -> Option<String> {
    for line in text.lines() {
        if line
            .to_ascii_lowercase()
            .contains(&label.to_ascii_lowercase())
        {
            if let Some((_, rest)) = line.split_once(':') {
                return Some(rest.trim().to_string());
            }
        }
    }
    None
}

pub struct DiscoveryResult {
    pub total_dirs: usize,
    pub changed_dirs: Vec<ChangedDir>,
    pub deleted_dirs: Vec<String>,
    pub usn_journal_id: String,
    pub next_usn: String,
}

pub fn discover_tree(
    folder_path: &str,
    force_full_scan: bool,
    known_dirs: &HashMap<String, KnownDir>,
    cancel: &AtomicBool,
    mut on_batch: impl FnMut(&[ChangedDir], usize, &str),
    mut on_progress: impl FnMut(usize, &str),
) -> Option<DiscoveryResult> {
    let mut current_journal = None;
    if let Some(drive) = folder_path.get(..2).filter(|s| s.ends_with(':')) {
        current_journal = query_usn_journal(drive);
    }

    let mut dir_queue: VecDeque<PathBuf> = VecDeque::new();
    dir_queue.push_back(PathBuf::from(folder_path));
    let mut visited: HashSet<String> = HashSet::new();
    let mut pending: Vec<ChangedDir> = Vec::new();
    let mut total_dirs = 0usize;
    let mut last_emit = Instant::now();
    let root_norm = normalize_asset_path(folder_path);

    while let Some(current) = dir_queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        total_dirs += 1;
        let current_s = current.to_string_lossy().to_string();
        let norm = normalize_asset_path(&current_s);
        visited.insert(norm.clone());

        let dir_mtime = mtime_ms(&current);
        let cached = known_dirs.get(&norm);
        let is_unchanged = !force_full_scan
            && cached.is_some()
            && cached.unwrap().status == "completed"
            && (cached.unwrap().mtime - dir_mtime).abs() < 1000;
        let is_root = norm == root_norm;
        if !is_unchanged || is_root {
            pending.push(ChangedDir {
                dir_path: current_s.clone(),
                mtime: dir_mtime,
            });
        }

        let now = Instant::now();
        if pending.len() >= 25
            || (!pending.is_empty() && now.duration_since(last_emit) >= Duration::from_millis(60))
        {
            on_batch(&pending, total_dirs, &current_s);
            pending.clear();
            last_emit = now;
        } else if now.duration_since(last_emit) >= Duration::from_millis(60) {
            on_progress(total_dirs, &current_s);
            last_emit = now;
        }

        if let Ok(rd) = std::fs::read_dir(&current) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if is_ignored_name(&name) {
                    continue;
                }
                if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    dir_queue.push_back(ent.path());
                }
            }
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    let mut deleted = Vec::new();
    for kd in known_dirs.keys() {
        if !visited.contains(kd) {
            deleted.push(kd.clone());
        }
    }

    Some(DiscoveryResult {
        total_dirs,
        changed_dirs: pending,
        deleted_dirs: deleted,
        usn_journal_id: current_journal
            .as_ref()
            .map(|j| j.journal_id.clone())
            .unwrap_or_default(),
        next_usn: current_journal
            .as_ref()
            .map(|j| j.next_usn.clone())
            .unwrap_or_default(),
    })
}

pub fn scan_single_directory(dir_path: &str, cancel: &AtomicBool) -> (Vec<AssetRecord>, i64) {
    let now = now_ms();
    let path = PathBuf::from(dir_path);
    if !path.exists() {
        return (vec![], 0);
    }
    let dir_mtime = mtime_ms(&path);
    let rd = match std::fs::read_dir(&path) {
        Ok(r) => r,
        Err(_) => return (vec![], dir_mtime),
    };
    let mut assets = Vec::new();
    for ent in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = ent.file_name().to_string_lossy().to_string();
        if is_ignored_name(&name) {
            continue;
        }
        let ft = ent.file_type().ok();
        let is_file = ft
            .as_ref()
            .map(|t| t.is_file() || t.is_symlink())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let full = ent.path();
        if full.is_dir() {
            continue;
        }
        let ext = full
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();
        let clean = ext.trim_start_matches('.');
        let category = category_for_ext(clean).to_string();
        let full_s = full.to_string_lossy().to_string();
        let meta = std::fs::metadata(&full).ok();
        let size = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
        let modified = meta.as_ref().map(mtime_from_meta).unwrap_or(now);
        assets.push(AssetRecord {
            id: generate_asset_id(&full_s),
            name,
            path: full_s,
            dir_path: dir_path.to_string(),
            extension: ext,
            size,
            created_at: modified,
            modified_at: modified,
            category,
            thumbnail_url: None,
            thumbnail_status: "none".into(),
            thumbnail_mtime: 0,
            is_custom_thumbnail: false,
            content_hash: None,
            tags: vec![],
            rating: 0,
            color_label: "none".into(),
            favorite: false,
            metadata: None,
        });
    }
    (assets, dir_mtime)
}

pub fn file_to_asset(file_path: &Path) -> Option<AssetRecord> {
    let name = file_path.file_name()?.to_string_lossy().to_string();
    if is_ignored_name(&name) {
        return None;
    }
    let full_s = file_path.to_string_lossy().to_string();
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default();
    let meta = std::fs::metadata(file_path).ok()?;
    if meta.is_dir() {
        return None;
    }
    let modified = mtime_from_meta(&meta);
    Some(AssetRecord {
        id: generate_asset_id(&full_s),
        name,
        path: full_s,
        dir_path: file_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        extension: ext.clone(),
        size: meta.len() as i64,
        created_at: modified,
        modified_at: modified,
        category: category_for_ext(ext.trim_start_matches('.')).into(),
        thumbnail_url: None,
        thumbnail_status: "none".into(),
        thumbnail_mtime: 0,
        is_custom_thumbnail: false,
        content_hash: None,
        tags: vec![],
        rating: 0,
        color_label: "none".into(),
        favorite: false,
        metadata: None,
    })
}

fn mtime_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .map(|m| mtime_from_meta(&m))
        .unwrap_or(0)
}

fn mtime_from_meta(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
