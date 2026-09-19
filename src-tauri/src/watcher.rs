use notify::{EventKind, RecursiveMode, Watcher};
use notify_debouncer_full::{new_debouncer, DebounceEventResult, Debouncer, FileIdMap};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::mime::is_ignored_name;
use crate::paths::{generate_asset_id, normalize_asset_path};
use crate::scanner::file_to_asset;

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Add(crate::database::AssetRecord),
    Change {
        asset_id: String,
        file_path: String,
        size: i64,
        modified_at: i64,
    },
    Unlink {
        asset_id: String,
    },
    UnlinkDir {
        dir_path: String,
    },
}

pub struct FolderWatcher {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    debouncer: Option<Debouncer<notify::RecommendedWatcher, FileIdMap>>,
    watched: HashMap<String, PathBuf>,
}

impl FolderWatcher {
    pub fn start(tx: mpsc::Sender<WatchEvent>) -> Self {
        let inner = Arc::new(Mutex::new(Inner {
            debouncer: None,
            watched: HashMap::new(),
        }));
        let tx2 = tx.clone();
        let debouncer = new_debouncer(
            Duration::from_millis(1000),
            Some(Duration::from_millis(100)),
            move |res: DebounceEventResult| {
                if let Ok(events) = res {
                    for ev in events {
                        handle_event(&tx2, &ev.event);
                    }
                }
            },
        )
        .ok();
        if let Ok(mut g) = inner.lock() {
            g.debouncer = debouncer;
        }
        Self { inner }
    }

    pub fn watch(&self, dir: &str) {
        let norm = normalize_asset_path(dir);
        let path = PathBuf::from(dir);
        if let Ok(mut g) = self.inner.lock() {
            if g.watched.contains_key(&norm) {
                return;
            }
            if let Some(d) = g.debouncer.as_mut() {
                let _ = d.watcher().watch(&path, RecursiveMode::Recursive);
                g.watched.insert(norm, path);
            }
        }
    }

    pub fn unwatch(&self, dir: &str) {
        let norm = normalize_asset_path(dir);
        if let Ok(mut g) = self.inner.lock() {
            let keys: Vec<String> = g.watched.keys().cloned().collect();
            for k in keys {
                if k == norm
                    || k.starts_with(&(norm.clone() + "/"))
                    || norm.starts_with(&(k.clone() + "/"))
                {
                    if let Some(p) = g.watched.remove(&k) {
                        if let Some(d) = g.debouncer.as_mut() {
                            let _ = d.watcher().unwatch(&p);
                        }
                    }
                }
            }
        }
    }

    pub fn close_all(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.watched.clear();
            g.debouncer = None;
        }
    }
}

fn handle_event(tx: &mpsc::Sender<WatchEvent>, event: &notify::Event) {
    for path in &event.paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_ignored_name(&name) && path.is_file() {
            continue;
        }
        // skip hidden path segments
        if path.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s.starts_with('.')
                || s.eq_ignore_ascii_case("node_modules")
                || s.eq_ignore_ascii_case("$RECYCLE.BIN")
        }) {
            continue;
        }
        match event.kind {
            EventKind::Create(_) => {
                if path.is_dir() {
                    continue;
                }
                if let Some(asset) = file_to_asset(path) {
                    let _ = tx.send(WatchEvent::Add(asset));
                }
            }
            EventKind::Modify(_) => {
                if path.is_dir() {
                    continue;
                }
                let file_path = path.to_string_lossy().to_string();
                let meta = std::fs::metadata(path).ok();
                let size = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
                let modified = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let _ = tx.send(WatchEvent::Change {
                    asset_id: generate_asset_id(&file_path),
                    file_path,
                    size,
                    modified_at: modified,
                });
            }
            EventKind::Remove(_) => {
                let s = path.to_string_lossy().to_string();
                if path.extension().is_none() {
                    let _ = tx.send(WatchEvent::UnlinkDir { dir_path: s });
                } else {
                    let _ = tx.send(WatchEvent::Unlink {
                        asset_id: generate_asset_id(&s),
                    });
                }
            }
            _ => {}
        }
    }
}

pub fn channel() -> (mpsc::Sender<WatchEvent>, Receiver<WatchEvent>) {
    mpsc::channel()
}
