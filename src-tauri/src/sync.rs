use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};

use crate::database::{AssetDatabase, LibraryFolderRecord};
use crate::hasher::compute_fast_file_hash;
use crate::paths::{
    normalize_asset_path, thumbnail_cache_dir, thumbnail_cache_path, thumbnail_file_usable,
    to_asset_url,
};
use crate::scanner::{discover_tree, query_usn_journal, scan_single_directory, KnownDir};
use crate::watcher::{FolderWatcher, WatchEvent};

pub struct SyncEngine {
    db: Arc<Mutex<AssetDatabase>>,
    data_dir: PathBuf,
    app: Arc<Mutex<Option<AppHandle>>>,
    watched: Mutex<HashSet<String>>,
    active_discovery: Arc<Mutex<HashSet<String>>>,
    discovery_scan_id: Arc<Mutex<HashMap<String, u64>>>,
    scan_id: AtomicU64,
    sync_paused: AtomicBool,
    destroyed: Arc<AtomicBool>,
    processing: Arc<AtomicBool>,
    startup_reconciled: AtomicBool,
    watcher: FolderWatcher,
    watch_rx: Mutex<Option<std::sync::mpsc::Receiver<WatchEvent>>>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Normalized folder paths whose index rows are still being deleted after unmount.
    /// Remounting the same path removes the entry so leftover deletes cannot eat new assets.
    pending_cleanup: Mutex<HashSet<String>>,
}

impl SyncEngine {
    pub fn new(data_dir: PathBuf, db: Arc<Mutex<AssetDatabase>>) -> Arc<Self> {
        // Mark any scans/tasks left over from a previous crash/exit before any
        // UI call (`library_get_initial_state`) reads folder statuses from DB.
        if let Ok(mut d) = db.lock() {
            d.mark_unfinished_scans_as_interrupted();
        }
        let paused = db
            .lock()
            .ok()
            .and_then(|d| d.get_setting("sync_paused"))
            .map(|v| v == "1")
            .unwrap_or(false);
        let (tx, rx) = crate::watcher::channel();
        let watcher = FolderWatcher::start(tx);
        let engine = Arc::new(Self {
            db,
            data_dir,
            app: Arc::new(Mutex::new(None)),
            watched: Mutex::new(HashSet::new()),
            active_discovery: Arc::new(Mutex::new(HashSet::new())),
            discovery_scan_id: Arc::new(Mutex::new(HashMap::new())),
            scan_id: AtomicU64::new(0),
            sync_paused: AtomicBool::new(paused),
            destroyed: Arc::new(AtomicBool::new(false)),
            processing: Arc::new(AtomicBool::new(false)),
            startup_reconciled: AtomicBool::new(false),
            watcher,
            watch_rx: Mutex::new(Some(rx)),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
            pending_cleanup: Mutex::new(HashSet::new()),
        });
        engine.spawn_watch_loop();
        engine
    }

    pub fn set_app(&self, app: AppHandle) {
        *self.app.lock().unwrap() = Some(app);
    }

    pub fn is_sync_paused(&self) -> bool {
        self.sync_paused.load(Ordering::Relaxed)
    }

    pub fn set_sync_paused(&self, paused: bool) {
        if self.sync_paused.swap(paused, Ordering::Relaxed) == paused {
            return;
        }
        if let Ok(mut db) = self.db.lock() {
            db.set_setting("sync_paused", if paused { "1" } else { "0" });
        }
        if paused {
            let folders: Vec<String> = self.watched.lock().unwrap().iter().cloned().collect();
            for f in folders {
                self.unwatch_folder(&f);
            }
        } else {
            let folders = self.db.lock().unwrap().get_mounted_folders();
            for folder in &folders {
                if folder.watch {
                    self.watch_folder(&folder.path);
                }
                self.check_folder_deltas(folder);
            }
            self.kick_queue();
        }
    }

    /// Ensure startup reconciliation runs once — triggered from
    /// `library_get_initial_state` after React has mounted its event listeners,
    /// eliminating the boot race where `scan:complete` fired before the UI was
    /// listening and left folders permanently stuck at a partial percentage.
    pub fn ensure_startup_reconciliation(self: &Arc<Self>) {
        if self.startup_reconciled.swap(true, Ordering::SeqCst) {
            return;
        }
        self.start_startup_reconciliation();
    }

    /// Reconcile any folder row that claims `status == 'scanning'` even though
    /// neither discovery nor any queued task is currently active for it.
    pub fn heal_stale_scanning_folders(&self) {
        let app = self.app.lock().unwrap().clone();
        reconcile_stuck_scanning_folders(&self.db, &app, &self.active_discovery);
    }

    pub fn start_startup_reconciliation(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        thread::spawn(move || {
            crate::jobs::lower_current_thread_priority();
            engine.log("startup reconciliation begin");
            let folders = engine.db.lock().unwrap().get_mounted_folders();
            if engine.sync_paused.load(Ordering::Relaxed) {
                engine.log("startup skipped: sync paused");
                engine.purge_orphaned_index();
                return;
            }
            engine.log(&format!("startup folders={}", folders.len()));
            for folder in &folders {
                if folder.watch {
                    engine.watch_folder(&folder.path);
                }
            }
            for folder in &folders {
                let interrupted = engine
                    .db
                    .lock()
                    .unwrap()
                    .get_interrupted_or_pending_directories(&normalize_asset_path(&folder.path));
                if !interrupted.is_empty() || folder.status == "interrupted" {
                    engine.resume_folder_scan(&folder.path);
                } else {
                    engine.check_folder_deltas(folder);
                }
            }
            engine.kick_queue();
            // Purge leftovers after scans are launched so a full-table cleanup
            // cannot stall the first mount/sync of a session.
            engine.purge_orphaned_index();
            engine.log("startup reconciliation end");
        });
    }

    fn purge_orphaned_index(&self) {
        if !self.active_discovery.lock().unwrap().is_empty() {
            self.log("orphan purge deferred: discovery active");
            return;
        }
        loop {
            if !self.active_discovery.lock().unwrap().is_empty() {
                self.log("orphan purge paused: discovery started");
                break;
            }
            let ids = self
                .db
                .lock()
                .unwrap()
                .purge_orphaned_asset_chunk(crate::database::CLEANUP_CHUNK);
            for id in &ids {
                let _ = std::fs::remove_file(self.thumbnail_path(id));
            }
            if ids.is_empty() {
                break;
            }
        }
        if self.active_discovery.lock().unwrap().is_empty() {
            self.db.lock().unwrap().purge_orphan_scan_rows();
        }
    }

    fn log(&self, msg: &str) {
        host_log(&self.data_dir, msg);
    }

    fn check_folder_deltas(&self, folder: &LibraryFolderRecord) {
        let drive = folder
            .path
            .get(..2)
            .filter(|s| s.ends_with(':'))
            .unwrap_or("");
        if !drive.is_empty()
            && !folder.last_known_usn.is_empty()
            && !folder.usn_journal_id.is_empty()
        {
            if let Some(info) = query_usn_journal(drive) {
                if info.journal_id == folder.usn_journal_id
                    && info.next_usn == folder.last_known_usn
                {
                    let (count, _) = self.db.lock().unwrap().update_folder_usn_and_stats(
                        &folder.path,
                        &info.journal_id,
                        &info.next_usn,
                        now_ms(),
                    );
                    self.emit(
                        "scan:complete",
                        serde_json::json!({
                            "folderPath": folder.path,
                            "totalFound": count,
                            "isUsnUnchanged": true
                        }),
                    );
                    return;
                }
                self.enqueue_folder_discovery(
                    &folder.path,
                    false,
                    &info.journal_id,
                    &info.next_usn,
                );
                return;
            }
        }
        self.enqueue_folder_discovery(&folder.path, false, "", "");
    }

    pub fn enqueue_folder_discovery(
        &self,
        folder_path: &str,
        force_full_scan: bool,
        usn_id: &str,
        usn_next: &str,
    ) {
        let norm = normalize_asset_path(folder_path);
        self.log(&format!(
            "enqueue discovery path={folder_path} norm={norm} force={force_full_scan}"
        ));
        self.active_discovery.lock().unwrap().insert(norm.clone());
        {
            // Hold pending_cleanup across the folder-row write so an in-flight
            // unmount cannot detach the folder after we decide to remount it.
            let mut pending = self.pending_cleanup.lock().unwrap();
            pending.remove(&norm);
            let mut db = self.db.lock().unwrap();
            if !db.is_folder_mounted(folder_path) {
                let name = std::path::Path::new(folder_path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| folder_path.to_string());
                db.upsert_folder(&LibraryFolderRecord {
                    id: format!("folder-{}", now_ms()),
                    path: folder_path.to_string(),
                    name,
                    asset_count: 0,
                    size_bytes: 0,
                    watch: true,
                    last_scanned: None,
                    last_known_mtime: None,
                    status: "scanning".into(),
                    usn_journal_id: String::new(),
                    last_known_usn: String::new(),
                    scan_progress: 0.0,
                    total_dirs: 0,
                    scanned_dirs: 0,
                });
            } else if force_full_scan {
                db.update_folder_progress(folder_path, 0.0, 0, 0, "scanning");
            } else {
                db.update_folder_status(folder_path, "scanning");
            }
        }
        {
            let mut db = self.db.lock().unwrap();
            if force_full_scan {
                db.clear_scanned_directories_for_folder(folder_path);
            } else {
                db.clear_stale_scanned_directories_for_folder(folder_path);
            }
        }
        self.emit(
            "indexing:progress",
            serde_json::json!({
                "isIndexing": true,
                "folderPath": folder_path,
                "totalFound": 0,
                "processed": 0,
                "totalDirs": 0,
                "scannedDirs": 0,
                "phase": "discovering"
            }),
        );

        let known: HashMap<String, KnownDir> = if force_full_scan {
            HashMap::new()
        } else {
            self.db
                .lock()
                .unwrap()
                .get_scanned_directories_map(folder_path)
                .into_iter()
                .map(|(p, rec)| {
                    (
                        p,
                        KnownDir {
                            mtime: rec.mtime,
                            status: rec.status,
                        },
                    )
                })
                .collect()
        };

        let scan_id = self.scan_id.fetch_add(1, Ordering::Relaxed) + 1;
        self.discovery_scan_id
            .lock()
            .unwrap()
            .insert(norm.clone(), scan_id);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flags
            .lock()
            .unwrap()
            .insert(norm.clone(), cancel.clone());

        let folder_path = folder_path.to_string();
        let usn_id = usn_id.to_string();
        let usn_next = usn_next.to_string();
        thread::spawn({
            let db = self.db.clone();
            let app_slot = self.app.clone();
            let app = self.app.lock().unwrap().clone();
            let discovery_map = self.discovery_scan_id.clone();
            let active_set = self.active_discovery.clone();
            let processing = self.processing.clone();
            let cancel_flags = self.cancel_flags.clone();
            let data_dir = self.data_dir.clone();
            move || {
                crate::jobs::lower_current_thread_priority();
                host_log(&data_dir, &format!("discovery thread start {folder_path}"));
                let last_progress = Arc::new(Mutex::new(None::<Instant>));
                let kick = {
                    let db = db.clone();
                    let app_slot = app_slot.clone();
                    let active_set = active_set.clone();
                    let processing = processing.clone();
                    let cancel_flags = cancel_flags.clone();
                    let data_dir = data_dir.clone();
                    Arc::new(move || {
                        kick_queue_inner(
                            db.clone(),
                            app_slot.clone(),
                            data_dir.clone(),
                            active_set.clone(),
                            processing.clone(),
                            cancel_flags.clone(),
                        );
                    })
                };
                let kick_batch = kick.clone();
                let batch_handler = |changed: &[crate::scanner::ChangedDir],
                                     total: usize,
                                     current: &str| {
                    if discovery_map.lock().unwrap().get(&norm) != Some(&scan_id) {
                        return;
                    }
                    if !db.lock().unwrap().is_folder_mounted(&folder_path) {
                        host_log(
                            &data_dir,
                            &format!("discovery batch skipped, not mounted {folder_path}"),
                        );
                        return;
                    }
                    if !changed.is_empty() {
                        let mut tasks = Vec::new();
                        {
                            let mut d = db.lock().unwrap();
                            for cd in changed {
                                d.record_directory_scan_start(&cd.dir_path, &folder_path, cd.mtime);
                                tasks.push((
                                    folder_path.clone(),
                                    cd.dir_path.clone(),
                                    "directory_scan".to_string(),
                                    3i64,
                                ));
                            }
                            d.enqueue_batch_sync_tasks(&tasks);
                        }
                        kick_batch();
                    }
                    let folder = db.lock().unwrap().get_folder_by_path(&folder_path);
                    let existing_total = folder.as_ref().map(|f| f.total_dirs).unwrap_or(0);
                    let new_total = existing_total.max(total as i64);
                    let pending = db
                        .lock()
                        .unwrap()
                        .count_pending_queue_tasks_for_folder(&folder_path);
                    let scanned = (new_total - pending).clamp(0, new_total);
                    let progress = compute_in_progress_pct(scanned, new_total);
                    db.lock().unwrap().update_folder_progress(
                        &folder_path,
                        progress,
                        scanned,
                        new_total,
                        "scanning",
                    );
                    if should_emit_progress(&last_progress, false) {
                        let asset_count = db.lock().unwrap().count_assets_for_folder(&folder_path);
                        emit_app(
                            &app,
                            "indexing:progress",
                            serde_json::json!({
                                "isIndexing": true,
                                "folderPath": folder_path,
                                "totalFound": asset_count,
                                "processed": scanned,
                                "totalDirs": new_total,
                                "scannedDirs": scanned,
                                "discoveredDirs": total,
                                "currentFolder": current,
                                "phase": "discovering",
                                "queueRemaining": pending
                            }),
                        );
                    }
                };

                let result = discover_tree(
                    &folder_path,
                    force_full_scan,
                    &known,
                    &cancel,
                    |c, t, p| batch_handler(c, t, p),
                    |total, current| {
                        if discovery_map.lock().unwrap().get(&norm) != Some(&scan_id) {
                            return;
                        }
                        if !should_emit_progress(&last_progress, false) {
                            return;
                        }
                        let folder = db.lock().unwrap().get_folder_by_path(&folder_path);
                        let pending = db
                            .lock()
                            .unwrap()
                            .count_pending_queue_tasks_for_folder(&folder_path);
                        emit_app(
                            &app,
                            "indexing:progress",
                            serde_json::json!({
                                "isIndexing": true,
                                "folderPath": folder_path,
                                "totalFound": folder.as_ref().map(|f| f.asset_count).unwrap_or(0),
                                "processed": folder.as_ref().map(|f| f.scanned_dirs).unwrap_or(0),
                                "totalDirs": folder.as_ref().map(|f| f.total_dirs).unwrap_or(0).max(total as i64),
                                "scannedDirs": folder.as_ref().map(|f| f.scanned_dirs).unwrap_or(0),
                                "discoveredDirs": total,
                                "currentFolder": current,
                                "phase": "discovering",
                                "queueRemaining": pending
                            }),
                        );
                    },
                );

                if discovery_map.lock().unwrap().get(&norm) != Some(&scan_id) {
                    host_log(&data_dir, &format!("discovery stale scan id {folder_path}"));
                    active_set.lock().unwrap().remove(&norm);
                    return;
                }
                if !db.lock().unwrap().is_folder_mounted(&folder_path) {
                    host_log(
                        &data_dir,
                        &format!("discovery abort, not mounted {folder_path}"),
                    );
                    active_set.lock().unwrap().remove(&norm);
                    return;
                }
                host_log(
                    &data_dir,
                    &format!(
                        "discovery done {folder_path} result={}",
                        if result.is_some() { "ok" } else { "cancelled" }
                    ),
                );
                if let Some(res) = result {
                    // deleted dirs
                    if !res.deleted_dirs.is_empty() {
                        let now = now_ms();
                        let map = db.lock().unwrap().get_scanned_directories_map(&folder_path);
                        let safe: Vec<String> = res
                            .deleted_dirs
                            .into_iter()
                            .filter(|d| {
                                let rec = map.get(d);
                                !(rec.is_some()
                                    && rec.unwrap().last_scanned > 0
                                    && now - rec.unwrap().last_scanned < 30_000)
                            })
                            .collect();
                        if !safe.is_empty() {
                            let ids = db.lock().unwrap().delete_directories_and_assets(&safe);
                            for id in ids {
                                emit_app(&app, "asset:removed", serde_json::json!(id));
                            }
                        }
                    }
                    // Enqueue remaining changed dirs BEFORE removing `norm` from
                    // `active_set` so the queue processor cannot finalize early.
                    if !res.changed_dirs.is_empty() {
                        let mut tasks = Vec::new();
                        {
                            let mut d = db.lock().unwrap();
                            for cd in &res.changed_dirs {
                                d.record_directory_scan_start(&cd.dir_path, &folder_path, cd.mtime);
                                tasks.push((
                                    folder_path.clone(),
                                    cd.dir_path.clone(),
                                    "directory_scan".to_string(),
                                    3i64,
                                ));
                            }
                            d.enqueue_batch_sync_tasks(&tasks);
                        }
                    }
                    // Atomically remove from `active_set` and inspect `pending`
                    // under the `active_set` lock so discovery and the queue
                    // processor can never race on finalization.
                    let (pending, total_dirs_i64, scanned, jid, nid) = {
                        let mut active = active_set.lock().unwrap();
                        active.remove(&norm);
                        let mut d = db.lock().unwrap();
                        let pending = d.count_pending_queue_tasks_for_folder(&folder_path);
                        let total_dirs_i64 = (res.total_dirs as i64).max(pending);
                        let scanned = (total_dirs_i64 - pending).clamp(0, total_dirs_i64);
                        let jid = if res.usn_journal_id.is_empty() {
                            usn_id
                        } else {
                            res.usn_journal_id
                        };
                        let nid = if res.next_usn.is_empty() {
                            usn_next
                        } else {
                            res.next_usn
                        };
                        if pending == 0 {
                            d.update_folder_progress(
                                &folder_path,
                                100.0,
                                total_dirs_i64,
                                total_dirs_i64,
                                "idle",
                            );
                        } else {
                            let progress = compute_in_progress_pct(scanned, total_dirs_i64);
                            d.update_folder_progress(
                                &folder_path,
                                progress,
                                scanned,
                                total_dirs_i64,
                                "scanning",
                            );
                        }
                        (pending, total_dirs_i64, scanned, jid, nid)
                    };
                    if pending == 0 {
                        let (count, _) = db.lock().unwrap().update_folder_usn_and_stats(
                            &folder_path,
                            &jid,
                            &nid,
                            now_ms(),
                        );
                        emit_app(
                            &app,
                            "indexing:progress",
                            serde_json::json!({
                                "isIndexing": false,
                                "folderPath": folder_path,
                                "totalFound": count,
                                "processed": total_dirs_i64,
                                "totalDirs": total_dirs_i64,
                                "scannedDirs": total_dirs_i64,
                                "discoveredDirs": total_dirs_i64,
                                "phase": "idle",
                                "queueRemaining": 0
                            }),
                        );
                        emit_app(
                            &app,
                            "scan:complete",
                            serde_json::json!({
                                "folderPath": folder_path,
                                "totalFound": count,
                                "checkedDirs": total_dirs_i64,
                                "changedDirs": 0
                            }),
                        );
                    } else {
                        let asset_count = db.lock().unwrap().count_assets_for_folder(&folder_path);
                        emit_app(
                            &app,
                            "indexing:progress",
                            serde_json::json!({
                                "isIndexing": true,
                                "folderPath": folder_path,
                                "totalFound": asset_count,
                                "processed": scanned,
                                "totalDirs": total_dirs_i64,
                                "scannedDirs": scanned,
                                "discoveredDirs": total_dirs_i64,
                                "phase": "scanning",
                                "queueRemaining": pending
                            }),
                        );
                    }
                } else {
                    active_set.lock().unwrap().remove(&norm);
                }
                kick();
            }
        });

        self.kick_queue();
    }

    pub fn resume_folder_scan(&self, folder_path: &str) {
        // Always resume via incremental discovery (`force_full_scan = false`):
        // already-completed unchanged directories are skipped immediately via
        // `known_dirs`, while interrupted/pending/undiscovered directories are
        // cleanly discovered and queued without duplicating `sync_queue` rows.
        self.db.lock().unwrap().clear_queue_for_folder(folder_path);
        self.enqueue_folder_discovery(folder_path, false, "", "");
    }

    pub fn cancel_scan(&self, folder_path: Option<&str>) {
        if let Some(fp) = folder_path {
            let norm = normalize_asset_path(fp);
            self.active_discovery.lock().unwrap().remove(&norm);
            if let Some(flag) = self.cancel_flags.lock().unwrap().get(&norm) {
                flag.store(true, Ordering::Relaxed);
            }
            self.db.lock().unwrap().clear_queue_for_folder(fp);
            self.db
                .lock()
                .unwrap()
                .update_folder_status(fp, "interrupted");
            self.emit(
                "scan:interrupted",
                serde_json::json!({
                    "folderPath": fp,
                    "reason": "Scan cancelled"
                }),
            );
        } else {
            self.active_discovery.lock().unwrap().clear();
            for flag in self.cancel_flags.lock().unwrap().values() {
                flag.store(true, Ordering::Relaxed);
            }
            let folders = self.db.lock().unwrap().get_mounted_folders();
            let mut interrupted = Vec::new();
            let mut db = self.db.lock().unwrap();
            for f in folders {
                db.clear_queue_for_folder(&f.path);
                if f.status == "scanning" {
                    db.update_folder_status(&f.path, "interrupted");
                    interrupted.push(f.path);
                }
            }
            drop(db);
            for folder_path in interrupted {
                self.emit(
                    "scan:interrupted",
                    serde_json::json!({
                        "folderPath": folder_path,
                        "reason": "Scan cancelled"
                    }),
                );
            }
        }
        self.emit(
            "indexing:progress",
            serde_json::json!({
                "isIndexing": false,
                "totalFound": 0,
                "processed": 0,
                "totalDirs": 0,
                "scannedDirs": 0,
                "phase": "idle"
            }),
        );
    }

    pub fn watch_folder(&self, dir_path: &str) -> bool {
        self.watched
            .lock()
            .unwrap()
            .insert(normalize_asset_path(dir_path));
        self.watcher.watch(dir_path);
        true
    }

    pub fn unwatch_folder(&self, dir_path: &str) -> bool {
        let norm = normalize_asset_path(dir_path);
        self.watched.lock().unwrap().retain(|w| {
            !(w == &norm
                || w.starts_with(&(norm.clone() + "/"))
                || norm.starts_with(&(w.clone() + "/")))
        });
        self.watcher.unwatch(dir_path);
        true
    }

    pub fn remove_folder(&self, folder_id_or_path: &str) -> bool {
        let folders = self.db.lock().unwrap().get_mounted_folders();
        let norm_arg = normalize_asset_path(folder_id_or_path);
        let target = folders
            .iter()
            .find(|f| f.id == folder_id_or_path || normalize_asset_path(&f.path) == norm_arg)
            .map(|f| f.path.clone())
            .unwrap_or_else(|| folder_id_or_path.to_string());
        let norm = normalize_asset_path(&target);

        self.discovery_scan_id.lock().unwrap().remove(&norm);
        self.unwatch_folder(&target);
        self.active_discovery.lock().unwrap().remove(&norm);
        if let Some(flag) = self.cancel_flags.lock().unwrap().get(&norm) {
            flag.store(true, Ordering::Relaxed);
        }

        // Folder row + queue go first, under pending_cleanup, so remount cannot
        // revive stale asset_count / USN and cannot race this detach.
        {
            let mut pending = self.pending_cleanup.lock().unwrap();
            pending.insert(norm.clone());
            let _ = self.db.lock().unwrap().detach_folder(&target);
        }
        self.emit(
            "indexing:progress",
            serde_json::json!({
                "isIndexing": false,
                "totalFound": 0,
                "processed": 0,
                "totalDirs": 0,
                "scannedDirs": 0,
                "phase": "idle"
            }),
        );
        crate::jobs::lower_current_thread_priority();
        loop {
            if !self.pending_cleanup.lock().unwrap().contains(&norm) {
                break;
            }
            if self.db.lock().unwrap().is_folder_mounted(&target) {
                break;
            }
            let (ids, more) = self
                .db
                .lock()
                .unwrap()
                .delete_index_chunk_for_prefix(&norm, crate::database::CLEANUP_CHUNK);
            for id in &ids {
                let _ = std::fs::remove_file(self.thumbnail_path(id));
            }
            if !more {
                break;
            }
        }
        self.pending_cleanup.lock().unwrap().remove(&norm);
        true
    }

    pub fn clear_database(&self) {
        self.cancel_scan(None);
        self.watched.lock().unwrap().clear();
        self.discovery_scan_id.lock().unwrap().clear();
        self.pending_cleanup.lock().unwrap().clear();
        self.watcher.close_all();
        let _ = self.db.lock().unwrap().clear_database();
        let cache = thumbnail_cache_dir(&self.data_dir);
        if let Ok(rd) = std::fs::read_dir(cache) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    pub fn destroy(&self) {
        self.destroyed.store(true, Ordering::Relaxed);
        self.watcher.close_all();
        self.db.lock().unwrap().close();
    }

    pub fn get_cache_dir(&self) -> PathBuf {
        thumbnail_cache_dir(&self.data_dir)
    }

    pub fn thumbnail_path(&self, asset_id: &str) -> PathBuf {
        thumbnail_cache_path(&self.data_dir, asset_id)
    }

    pub fn get_queue_stats(&self) -> serde_json::Value {
        self.db.lock().unwrap().get_queue_stats()
    }

    pub fn kick_queue(&self) {
        kick_queue_inner(
            self.db.clone(),
            self.app.clone(),
            self.data_dir.clone(),
            self.active_discovery.clone(),
            self.processing.clone(),
            self.cancel_flags.clone(),
        );
    }
}

struct QueueProcessingGuard(Arc<AtomicBool>);
impl Drop for QueueProcessingGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn kick_queue_inner(
    db: Arc<Mutex<AssetDatabase>>,
    app_slot: Arc<Mutex<Option<AppHandle>>>,
    data_dir: PathBuf,
    active_discovery: Arc<Mutex<HashSet<String>>>,
    processing: Arc<AtomicBool>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
) {
    if processing.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app_slot.lock().unwrap().clone();
    thread::spawn(move || {
        crate::jobs::lower_current_thread_priority();
        let _guard = QueueProcessingGuard(processing.clone());
        host_log(&data_dir, "queue processor start");
        let mut last_progress: Option<Instant> = None;
        loop {
            let task = db.lock().unwrap().get_next_queue_task();
            let Some(task) = task else {
                if !active_discovery.lock().unwrap().is_empty() {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
                reconcile_stuck_scanning_folders(&db, &app, &active_discovery);
                processing.store(false, Ordering::SeqCst);
                if db.lock().unwrap().get_next_queue_task().is_some()
                    && !processing.swap(true, Ordering::SeqCst)
                {
                    continue;
                }
                host_log(&data_dir, "queue processor idle");
                break;
            };
            if !db.lock().unwrap().is_folder_mounted(&task.folder_root) {
                db.lock()
                    .unwrap()
                    .update_queue_task_status(&task.id, "cancelled", None);
                continue;
            }
            db.lock()
                .unwrap()
                .update_queue_task_status(&task.id, "processing", None);
            let cancel = cancel_flags
                .lock()
                .unwrap()
                .entry(normalize_asset_path(&task.folder_root))
                .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                .clone();
            let scan_outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                scan_single_directory(&task.dir_path, &cancel)
            }));
            let (items, dir_mtime) = match scan_outcome {
                Ok(v) => v,
                Err(_) => {
                    host_log(&data_dir, &format!("scan panic for {}", task.dir_path));
                    db.lock().unwrap().update_queue_task_status(
                        &task.id,
                        "failed",
                        Some("directory scan panicked"),
                    );
                    continue;
                }
            };
            if cancel.load(Ordering::Relaxed) {
                db.lock()
                    .unwrap()
                    .update_queue_task_status(&task.id, "cancelled", None);
                db.lock()
                    .unwrap()
                    .record_directory_scan_interrupted(&task.dir_path, &task.folder_root);
                continue;
            }
            let delta = db.lock().unwrap().reconcile_directory_delta(
                &task.dir_path,
                &task.folder_root,
                &items,
                dir_mtime,
            );
            let mut to_send = delta.added;
            to_send.extend(delta.updated);
            for item in &mut to_send {
                if item.thumbnail_url.is_none()
                    && matches!(item.category.as_str(), "3d" | "video" | "image" | "audio")
                {
                    let cache = thumbnail_cache_path(&data_dir, &item.id);
                    if thumbnail_file_usable(&cache) {
                        item.thumbnail_url = Some(to_asset_url(&cache.to_string_lossy()));
                        item.thumbnail_status = "ready".into();
                    }
                }
            }
            if !to_send.is_empty() {
                emit_app(
                    &app,
                    "asset:batch",
                    serde_json::to_value(&to_send).unwrap_or_default(),
                );
            }
            for id in delta.deleted_ids {
                emit_app(&app, "asset:removed", serde_json::json!(id));
            }
            db.lock().unwrap().record_directory_scan_complete(
                &task.dir_path,
                &task.folder_root,
                dir_mtime,
                items.len() as i64,
            );
            db.lock()
                .unwrap()
                .update_queue_task_status(&task.id, "completed", None);

            // Coordinate completion atomically under `active_discovery` lock
            // so the discovery thread and queue processor can never race.
            let norm_root = normalize_asset_path(&task.folder_root);
            let (pending, total_dirs, scanned_dirs, disc_active, done, folder) = {
                let active = active_discovery.lock().unwrap();
                let disc_active = active.contains(&norm_root);
                let mut d = db.lock().unwrap();
                let pending = d.count_pending_queue_tasks_for_folder(&task.folder_root);
                let folder = d.get_folder_by_path(&task.folder_root);
                let total_dirs = folder
                    .as_ref()
                    .map(|f| f.total_dirs.max(pending).max(1))
                    .unwrap_or_else(|| pending.max(1));
                let scanned_dirs = (total_dirs - pending).clamp(0, total_dirs);
                let done = pending == 0 && !disc_active;
                let progress = if done {
                    100.0
                } else {
                    compute_in_progress_pct(scanned_dirs, total_dirs)
                };
                d.update_folder_progress(
                    &task.folder_root,
                    progress,
                    scanned_dirs,
                    total_dirs,
                    if done { "idle" } else { "scanning" },
                );
                (pending, total_dirs, scanned_dirs, disc_active, done, folder)
            };
            let due = last_progress
                .map(|t| t.elapsed() >= PROGRESS_MIN_INTERVAL)
                .unwrap_or(true);
            if done {
                let (count, _) = db.lock().unwrap().update_folder_usn_and_stats(
                    &task.folder_root,
                    folder
                        .as_ref()
                        .map(|f| f.usn_journal_id.as_str())
                        .unwrap_or(""),
                    folder
                        .as_ref()
                        .map(|f| f.last_known_usn.as_str())
                        .unwrap_or(""),
                    now_ms(),
                );
                emit_app(
                    &app,
                    "indexing:progress",
                    serde_json::json!({
                        "isIndexing": false,
                        "folderPath": task.folder_root,
                        "totalFound": count,
                        "processed": total_dirs,
                        "totalDirs": total_dirs,
                        "scannedDirs": total_dirs,
                        "discoveredDirs": total_dirs,
                        "currentFolder": task.dir_path,
                        "phase": "idle",
                        "queueRemaining": 0
                    }),
                );
                emit_app(
                    &app,
                    "scan:complete",
                    serde_json::json!({
                        "folderPath": task.folder_root,
                        "totalFound": count,
                        "checkedDirs": total_dirs,
                        "changedDirs": total_dirs
                    }),
                );
            } else if due {
                last_progress = Some(Instant::now());
                let asset_count = db.lock().unwrap().count_assets_for_folder(&task.folder_root);
                emit_app(
                    &app,
                    "indexing:progress",
                    serde_json::json!({
                        "isIndexing": true,
                        "folderPath": task.folder_root,
                        "totalFound": asset_count,
                        "processed": scanned_dirs,
                        "totalDirs": total_dirs,
                        "scannedDirs": scanned_dirs,
                        "discoveredDirs": total_dirs,
                        "currentFolder": task.dir_path,
                        "phase": if disc_active { "discovering" } else { "scanning" },
                        "queueRemaining": pending
                    }),
                );
            }
        }
    });
}

impl SyncEngine {
    fn spawn_watch_loop(self: &Arc<Self>) {
        let rx = self.watch_rx.lock().unwrap().take();
        let Some(rx) = rx else {
            return;
        };
        let db = self.db.clone();
        let app = self.app.clone();
        let data_dir = self.data_dir.clone();
        let destroyed = self.destroyed.clone();
        thread::spawn(move || {
            while !destroyed.load(Ordering::Relaxed) {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(WatchEvent::Add(mut asset)) => {
                        if !db.lock().unwrap().is_folder_mounted(&asset.dir_path) {
                            continue;
                        }
                        if asset.thumbnail_url.is_none()
                            && matches!(asset.category.as_str(), "3d" | "video" | "image" | "audio")
                        {
                            let cache = thumbnail_cache_path(&data_dir, &asset.id);
                            if thumbnail_file_usable(&cache) {
                                asset.thumbnail_url = Some(to_asset_url(&cache.to_string_lossy()));
                                asset.thumbnail_status = "ready".into();
                            }
                        }
                        {
                            let mut d = db.lock().unwrap();
                            d.upsert_assets(&[asset.clone()]);
                            d.record_directory_scan_complete(
                                &asset.dir_path,
                                &asset.dir_path,
                                now_ms(),
                                1,
                            );
                        }
                        emit_app(
                            &app.lock().unwrap(),
                            "asset:batch",
                            serde_json::to_value(&[asset]).unwrap_or_default(),
                        );
                    }
                    Ok(WatchEvent::Change {
                        asset_id,
                        file_path,
                        size,
                        modified_at,
                    }) => {
                        if !db.lock().unwrap().is_folder_mounted(&file_path) {
                            continue;
                        }
                        let existing = db.lock().unwrap().get_asset_by_id(&asset_id);
                        let is_media = existing
                            .as_ref()
                            .map(|e| {
                                matches!(e.category.as_str(), "3d" | "video" | "image" | "audio")
                            })
                            .unwrap_or(false);
                        let mut should_invalidate = is_media
                            && !existing
                                .as_ref()
                                .map(|e| e.is_custom_thumbnail)
                                .unwrap_or(false);
                        let mut new_hash = String::new();
                        if is_media {
                            new_hash = compute_fast_file_hash(
                                std::path::Path::new(&file_path),
                                Some(size as u64),
                            );
                            if let Some(ex) = &existing {
                                if let Some(h) = &ex.content_hash {
                                    if !new_hash.is_empty() && h == &new_hash {
                                        should_invalidate = false;
                                    }
                                }
                            }
                        }
                        if should_invalidate {
                            let cache = thumbnail_cache_path(&data_dir, &asset_id);
                            let _ = std::fs::remove_file(cache);
                        }
                        {
                            let mut d = db.lock().unwrap();
                            if !new_hash.is_empty() && should_invalidate {
                                d.update_asset_content_hash(&asset_id, &new_hash);
                            }
                            d.update_asset_stats(&[(
                                asset_id.clone(),
                                size,
                                modified_at,
                                modified_at,
                                should_invalidate,
                            )]);
                            if let Some(ex) = &existing {
                                d.record_directory_scan_complete(
                                    &ex.dir_path,
                                    &ex.dir_path,
                                    now_ms(),
                                    1,
                                );
                            }
                        }
                        let payload = serde_json::json!([{
                            "id": asset_id,
                            "size": size,
                            "modifiedAt": modified_at,
                            "createdAt": modified_at,
                            "thumbnailStatus": if should_invalidate { serde_json::Value::String("pending".into()) } else { serde_json::Value::String(existing.as_ref().map(|e| e.thumbnail_status.clone()).unwrap_or_else(|| "none".into())) },
                            "thumbnailUrl": if should_invalidate { serde_json::Value::Null } else { existing.as_ref().and_then(|e| e.thumbnail_url.clone()).map(serde_json::Value::String).unwrap_or(serde_json::Value::Null) }
                        }]);
                        emit_app(&app.lock().unwrap(), "asset:updates", payload);
                    }
                    Ok(WatchEvent::Unlink { asset_id }) => {
                        let existing = db.lock().unwrap().get_asset_by_id(&asset_id);
                        if let Some(ex) = existing {
                            if !db.lock().unwrap().is_folder_mounted(&ex.path) {
                                continue;
                            }
                            let mut d = db.lock().unwrap();
                            d.delete_asset_by_id(&asset_id);
                            d.record_directory_scan_complete(
                                &ex.dir_path,
                                &ex.dir_path,
                                now_ms(),
                                0,
                            );
                        }
                        emit_app(
                            &app.lock().unwrap(),
                            "asset:removed",
                            serde_json::json!(asset_id),
                        );
                    }
                    Ok(WatchEvent::UnlinkDir { dir_path }) => {
                        if !db.lock().unwrap().is_folder_mounted(&dir_path) {
                            continue;
                        }
                        let ids = db
                            .lock()
                            .unwrap()
                            .delete_directories_and_assets(&[dir_path]);
                        for id in ids {
                            emit_app(&app.lock().unwrap(), "asset:removed", serde_json::json!(id));
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        emit_app(&self.app.lock().unwrap(), event, payload);
    }
}

const PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(250);

fn should_emit_progress(last: &Mutex<Option<Instant>>, force: bool) -> bool {
    let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let due = match *guard {
        None => true,
        Some(t) => now.duration_since(t) >= PROGRESS_MIN_INTERVAL,
    };
    if force || due {
        *guard = Some(now);
        true
    } else {
        false
    }
}

fn emit_app(app: &Option<AppHandle>, event: &str, payload: serde_json::Value) {
    if let Some(app) = app {
        let _ = app.emit(event, payload);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn compute_in_progress_pct(scanned: i64, total: i64) -> f64 {
    if total <= 0 {
        return 0.0;
    }
    ((scanned as f64 / total as f64) * 100.0).floor().clamp(0.0, 99.0)
}

/// Safety-net sweep: if any mounted folder still says `status == 'scanning'`
/// while neither discovery nor any queued task exists for it, finalize it to
/// `'idle'` (100%) and emit `scan:complete` so the UI can never stay stuck.
fn reconcile_stuck_scanning_folders(
    db: &Arc<Mutex<AssetDatabase>>,
    app: &Option<AppHandle>,
    active_discovery: &Arc<Mutex<HashSet<String>>>,
) {
    let mut completed_events: Vec<(String, i64, i64)> = Vec::new();
    {
        let active = active_discovery.lock().unwrap();
        let mut d = db.lock().unwrap();
        let folders = d.get_mounted_folders();
        for f in folders {
            if f.status != "scanning" {
                continue;
            }
            let norm = normalize_asset_path(&f.path);
            if active.contains(&norm) {
                continue;
            }
            if d.count_pending_queue_tasks_for_folder(&f.path) > 0 {
                continue;
            }
            let total = f.total_dirs.max(f.scanned_dirs);
            d.update_folder_progress(&f.path, 100.0, total, total, "idle");
            let (count, _) =
                d.update_folder_usn_and_stats(&f.path, &f.usn_journal_id, &f.last_known_usn, now_ms());
            completed_events.push((f.path, count, total));
        }
    }
    for (folder_path, count, total) in completed_events {
        emit_app(
            app,
            "indexing:progress",
            serde_json::json!({
                "isIndexing": false,
                "folderPath": folder_path,
                "totalFound": count,
                "processed": total,
                "totalDirs": total,
                "scannedDirs": total,
                "discoveredDirs": total,
                "phase": "idle",
                "queueRemaining": 0
            }),
        );
        emit_app(
            app,
            "scan:complete",
            serde_json::json!({
                "folderPath": folder_path,
                "totalFound": count,
                "checkedDirs": total,
                "changedDirs": total
            }),
        );
    }
}

fn host_log(data_dir: &PathBuf, msg: &str) {
    let line = format!("{} [SYNC] {msg}\n", now_ms());
    println!("[SYNC] {msg}");
    crate::database::append_bounded_log(&data_dir.join("debug.log"), &line);
}
