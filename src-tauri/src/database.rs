use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::paths::normalize_asset_path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRecord {
    pub id: String,
    pub name: String,
    pub path: String,
    pub dir_path: String,
    pub extension: String,
    pub size: i64,
    pub created_at: i64,
    pub modified_at: i64,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    pub thumbnail_status: String,
    #[serde(default)]
    pub thumbnail_mtime: i64,
    #[serde(default)]
    pub is_custom_thumbnail: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub rating: i64,
    #[serde(default)]
    pub color_label: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderRecord {
    pub id: String,
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub asset_count: i64,
    #[serde(default)]
    pub size_bytes: i64,
    #[serde(default = "default_true")]
    pub watch: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scanned: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_known_mtime: Option<i64>,
    #[serde(default = "default_idle")]
    pub status: String,
    #[serde(default)]
    pub usn_journal_id: String,
    #[serde(default)]
    pub last_known_usn: String,
    #[serde(default)]
    pub scan_progress: f64,
    #[serde(default)]
    pub total_dirs: i64,
    #[serde(default)]
    pub scanned_dirs: i64,
}

fn default_true() -> bool {
    true
}
fn default_idle() -> String {
    "idle".into()
}

#[derive(Debug, Clone)]
pub struct DirectoryScanRecord {
    pub path: String,
    #[allow(dead_code)]
    pub folder_root: String,
    pub mtime: i64,
    #[allow(dead_code)]
    pub last_scanned: i64,
    pub status: String,
    #[allow(dead_code)]
    pub item_count: i64,
    #[allow(dead_code)]
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SyncQueueTask {
    pub id: String,
    pub folder_root: String,
    pub dir_path: String,
    #[allow(dead_code)]
    pub task_type: String,
    #[allow(dead_code)]
    pub priority: i64,
    #[allow(dead_code)]
    pub status: String,
    #[allow(dead_code)]
    pub retry_count: i64,
    #[allow(dead_code)]
    pub created_at: i64,
    #[allow(dead_code)]
    pub updated_at: i64,
    #[allow(dead_code)]
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyConflict {
    #[serde(rename = "type")]
    pub kind: String,
    pub existing_path: String,
    pub existing_name: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct DirDelta {
    pub added: Vec<AssetRecord>,
    pub updated: Vec<AssetRecord>,
    pub deleted_ids: Vec<String>,
    #[allow(dead_code)]
    pub all_in_dir: Vec<AssetRecord>,
}

pub struct AssetDatabase {
    conn: Connection,
    app_data_path: PathBuf,
}

impl AssetDatabase {
    pub fn open(app_data_path: &Path) -> rusqlite::Result<Self> {
        std::fs::create_dir_all(app_data_path).ok();
        let db_path = app_data_path.join("library.db");
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            r"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -64000;
            PRAGMA busy_timeout = 10000;
            ",
        )?;
        let mut db = Self {
            conn,
            app_data_path: app_data_path.to_path_buf(),
        };
        db.init_schema();
        db.clean_and_deduplicate();
        Ok(db)
    }

    fn log(&self, msg: &str) {
        let line = format!("{} {msg}\n", chrono_like());
        let path = self.app_data_path.join("debug.log");
        append_bounded_log(&path, &line);
        println!("[DB] {msg}");
    }

    fn init_schema(&mut self) {
        let _ = self.conn.execute_batch(
            r"
            CREATE TABLE IF NOT EXISTS debug_log (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              timestamp INTEGER,
              event TEXT,
              details TEXT
            );
            CREATE TABLE IF NOT EXISTS folders (
              id TEXT PRIMARY KEY,
              path TEXT UNIQUE NOT NULL,
              name TEXT NOT NULL,
              asset_count INTEGER DEFAULT 0,
              size_bytes INTEGER DEFAULT 0,
              watch INTEGER DEFAULT 1,
              last_scanned INTEGER DEFAULT 0,
              last_known_mtime INTEGER DEFAULT 0,
              status TEXT DEFAULT 'idle',
              usn_journal_id TEXT DEFAULT '',
              last_known_usn TEXT DEFAULT '',
              scan_progress REAL DEFAULT 0,
              total_dirs INTEGER DEFAULT 0,
              scanned_dirs INTEGER DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS assets (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              path TEXT NOT NULL,
              dir_path TEXT NOT NULL,
              extension TEXT NOT NULL,
              size INTEGER DEFAULT 0,
              created_at INTEGER DEFAULT 0,
              modified_at INTEGER DEFAULT 0,
              category TEXT NOT NULL,
              thumbnail_url TEXT,
              thumbnail_status TEXT DEFAULT 'none',
              thumbnail_mtime INTEGER DEFAULT 0,
              is_custom_thumbnail INTEGER DEFAULT 0,
              content_hash TEXT DEFAULT '',
              tags TEXT DEFAULT '[]',
              rating INTEGER DEFAULT 0,
              color_label TEXT DEFAULT 'none',
              favorite INTEGER DEFAULT 0,
              metadata TEXT DEFAULT '{}',
              indexed_at INTEGER DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS scanned_directories (
              path TEXT PRIMARY KEY,
              folder_root TEXT NOT NULL,
              mtime INTEGER NOT NULL,
              last_scanned INTEGER NOT NULL,
              status TEXT NOT NULL DEFAULT 'completed',
              item_count INTEGER DEFAULT 0,
              error_message TEXT DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS sync_queue (
              id TEXT PRIMARY KEY,
              folder_root TEXT NOT NULL,
              dir_path TEXT NOT NULL,
              task_type TEXT NOT NULL,
              priority INTEGER DEFAULT 0,
              status TEXT NOT NULL DEFAULT 'queued',
              retry_count INTEGER DEFAULT 0,
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL,
              error_message TEXT DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS app_settings (
              key TEXT PRIMARY KEY,
              value TEXT NOT NULL
            );
            ",
        );
        let migrations = [
            "ALTER TABLE folders ADD COLUMN scan_progress REAL DEFAULT 0;",
            "ALTER TABLE folders ADD COLUMN total_dirs INTEGER DEFAULT 0;",
            "ALTER TABLE folders ADD COLUMN scanned_dirs INTEGER DEFAULT 0;",
            "ALTER TABLE folders ADD COLUMN status TEXT DEFAULT 'idle';",
            "ALTER TABLE folders ADD COLUMN usn_journal_id TEXT DEFAULT '';",
            "ALTER TABLE folders ADD COLUMN last_known_usn TEXT DEFAULT '';",
            "ALTER TABLE scanned_directories ADD COLUMN status TEXT DEFAULT 'completed';",
            "ALTER TABLE scanned_directories ADD COLUMN item_count INTEGER DEFAULT 0;",
            "ALTER TABLE scanned_directories ADD COLUMN error_message TEXT DEFAULT '';",
            "ALTER TABLE assets ADD COLUMN thumbnail_mtime INTEGER DEFAULT 0;",
            "ALTER TABLE assets ADD COLUMN is_custom_thumbnail INTEGER DEFAULT 0;",
            "ALTER TABLE assets ADD COLUMN content_hash TEXT DEFAULT '';",
        ];
        for sql in migrations {
            let _ = self.conn.execute(sql, []);
        }
        let _ = self.conn.execute_batch(
            r"
            CREATE INDEX IF NOT EXISTS idx_assets_dir ON assets(dir_path);
            CREATE INDEX IF NOT EXISTS idx_assets_category ON assets(category);
            CREATE INDEX IF NOT EXISTS idx_assets_favorite ON assets(favorite);
            CREATE INDEX IF NOT EXISTS idx_assets_name ON assets(name);
            CREATE INDEX IF NOT EXISTS idx_assets_path ON assets(path);
            CREATE INDEX IF NOT EXISTS idx_folders_path ON folders(path);
            CREATE INDEX IF NOT EXISTS idx_scanned_dirs_root ON scanned_directories(folder_root);
            CREATE INDEX IF NOT EXISTS idx_scanned_dirs_status ON scanned_directories(status);
            CREATE INDEX IF NOT EXISTS idx_sync_queue_status_prio ON sync_queue(status, priority DESC, created_at ASC);
            CREATE INDEX IF NOT EXISTS idx_sync_queue_folder ON sync_queue(folder_root);
            ",
        );
    }

    fn tx<T>(
        &mut self,
        action: impl Fn(&Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let mut attempts = 0;
        loop {
            attempts += 1;
            let started = self.conn.execute_batch("BEGIN IMMEDIATE");
            match started {
                Ok(()) => match action(&self.conn) {
                    Ok(v) => {
                        self.conn.execute_batch("COMMIT")?;
                        return Ok(v);
                    }
                    Err(e) => {
                        let _ = self.conn.execute_batch("ROLLBACK");
                        if is_busy(&e) && attempts < 10 {
                            std::thread::sleep(std::time::Duration::from_millis(
                                attempts as u64 * 25,
                            ));
                            continue;
                        }
                        return Err(e);
                    }
                },
                Err(e) => {
                    if is_busy(&e) && attempts < 10 {
                        std::thread::sleep(std::time::Duration::from_millis(attempts as u64 * 25));
                        continue;
                    }
                    return Err(e);
                }
            }
        }
    }

    fn clean_and_deduplicate(&mut self) {
        let _ = self.tx(|conn| {
            conn.execute_batch(
                r"
                DELETE FROM assets WHERE rowid NOT IN (
                  SELECT MIN(rowid) FROM assets GROUP BY LOWER(REPLACE(path, CHAR(92), '/'))
                );
                DELETE FROM folders WHERE rowid NOT IN (
                  SELECT MIN(rowid) FROM folders GROUP BY LOWER(REPLACE(path, CHAR(92), '/'))
                );
                ",
            )
        });
        for file in [
            "assets_cache.json",
            "assets_cache.migrated.json",
            "mounted_folders.json",
            "user_metadata.json",
        ] {
            let p = self.app_data_path.join(file);
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn get_mounted_folders(&self) -> Vec<LibraryFolderRecord> {
        let mut stmt = match self.conn.prepare("SELECT * FROM folders ORDER BY name ASC") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map([], row_to_folder)
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    pub fn get_folder_by_path(&self, folder_path: &str) -> Option<LibraryFolderRecord> {
        let norm = normalize_asset_path(folder_path);
        self.conn
            .query_row(
                r"SELECT * FROM folders
                  WHERE TRIM(LOWER(REPLACE(path, CHAR(92), '/')), '/') = ?1
                     OR path = ?2 OR id = ?2",
                params![norm, folder_path],
                row_to_folder,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn upsert_folder(&mut self, folder: &LibraryFolderRecord) {
        let _ = self.conn.execute(
            r"INSERT INTO folders (
                id, path, name, asset_count, size_bytes, watch, last_scanned, last_known_mtime,
                status, usn_journal_id, last_known_usn, scan_progress, total_dirs, scanned_dirs
              ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
              ON CONFLICT(path) DO UPDATE SET
                name = excluded.name,
                asset_count = CASE WHEN excluded.asset_count > 0 THEN excluded.asset_count ELSE folders.asset_count END,
                size_bytes = CASE WHEN excluded.size_bytes > 0 THEN excluded.size_bytes ELSE folders.size_bytes END,
                watch = excluded.watch,
                last_scanned = CASE WHEN excluded.last_scanned > 0 THEN excluded.last_scanned ELSE folders.last_scanned END,
                last_known_mtime = CASE WHEN excluded.last_known_mtime > 0 THEN excluded.last_known_mtime ELSE folders.last_known_mtime END,
                status = CASE WHEN excluded.status != 'idle' THEN excluded.status ELSE folders.status END,
                usn_journal_id = CASE WHEN excluded.usn_journal_id != '' THEN excluded.usn_journal_id ELSE folders.usn_journal_id END,
                last_known_usn = CASE WHEN excluded.last_known_usn != '' THEN excluded.last_known_usn ELSE folders.last_known_usn END,
                scan_progress = CASE WHEN excluded.scan_progress > 0 THEN excluded.scan_progress ELSE folders.scan_progress END,
                total_dirs = CASE WHEN excluded.total_dirs > 0 THEN excluded.total_dirs ELSE folders.total_dirs END,
                scanned_dirs = CASE WHEN excluded.scanned_dirs > 0 THEN excluded.scanned_dirs ELSE folders.scanned_dirs END",
            params![
                folder.id,
                folder.path,
                folder.name,
                folder.asset_count,
                folder.size_bytes,
                if folder.watch { 1 } else { 0 },
                folder.last_scanned.unwrap_or(0),
                folder.last_known_mtime.unwrap_or(0),
                folder.status,
                folder.usn_journal_id,
                folder.last_known_usn,
                folder.scan_progress,
                folder.total_dirs,
                folder.scanned_dirs
            ],
        );
    }

    pub fn update_folder_status(&mut self, folder_path: &str, status: &str) {
        let norm = normalize_asset_path(folder_path);
        let _ = self.conn.execute(
            r"UPDATE folders SET status = ?1
              WHERE TRIM(LOWER(REPLACE(path, CHAR(92), '/')), '/') = ?2 OR path = ?3 OR id = ?3",
            params![status, norm, folder_path],
        );
    }

    pub fn update_folder_progress(
        &mut self,
        folder_path: &str,
        progress: f64,
        scanned_dirs: i64,
        total_dirs: i64,
        status: &str,
    ) {
        let norm = normalize_asset_path(folder_path);
        let progress = progress.clamp(0.0, 100.0);
        let _ = self.conn.execute(
            r"UPDATE folders SET scan_progress = ?1, scanned_dirs = ?2, total_dirs = ?3, status = ?4
              WHERE TRIM(LOWER(REPLACE(path, CHAR(92), '/')), '/') = ?5 OR path = ?6 OR id = ?6",
            params![
                progress,
                scanned_dirs,
                total_dirs,
                status,
                norm,
                folder_path
            ],
        );
    }

    pub fn save_mounted_folders(&mut self, folders: &[LibraryFolderRecord]) {
        // Upsert only. For already-mounted folders, SyncEngine owns live scan
        // status/progress/counts — do NOT overwrite them with stale UI snapshots
        // (which previously clobbered finished 'idle' folders back to 'scanning').
        let existing = self.get_mounted_folders();
        let _ = self.tx(|conn| {
            for f in folders {
                let norm = normalize_asset_path(&f.path);
                let existing_match = existing.iter().find(|e| normalize_asset_path(&e.path) == norm);
                if let Some(ex) = existing_match {
                    conn.execute(
                        r"UPDATE folders SET name = ?1, watch = ?2 WHERE id = ?3",
                        params![f.name, if f.watch { 1 } else { 0 }, ex.id],
                    )?;
                    continue;
                }
                conn.execute(
                    r"INSERT INTO folders (
                        id, path, name, asset_count, size_bytes, watch, last_scanned, last_known_mtime,
                        status, usn_journal_id, last_known_usn, scan_progress, total_dirs, scanned_dirs
                      ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
                      ON CONFLICT(path) DO UPDATE SET
                        name = excluded.name,
                        watch = excluded.watch",
                    params![
                        f.id,
                        f.path,
                        f.name,
                        f.asset_count,
                        f.size_bytes,
                        if f.watch { 1 } else { 0 },
                        f.last_scanned.unwrap_or(0),
                        f.last_known_mtime.unwrap_or(0),
                        f.status,
                        f.usn_journal_id,
                        f.last_known_usn,
                        f.scan_progress,
                        f.total_dirs,
                        f.scanned_dirs,
                    ],
                )?;
            }
            Ok(())
        });
    }

    pub fn clear_scanned_directories_for_folder(&mut self, folder_path: &str) {
        let norm = normalize_asset_path(folder_path);
        let like = prefix_like(&norm);
        let win = win_prefix(&norm);
        let win_like = win_prefix_like(&norm);
        let root_n = sql_norm_path("folder_root");
        let path_n = sql_norm_path("path");
        let _ = self.tx(|conn| {
            conn.execute(
                &format!(
                    r"DELETE FROM scanned_directories
                      WHERE {root_n} = ?1 OR {root_n} LIKE ?2
                         OR {path_n} = ?1 OR {path_n} LIKE ?2
                         OR folder_root = ?3 OR folder_root LIKE ?4
                         OR path = ?3 OR path LIKE ?4"
                ),
                params![norm, like, win, win_like],
            )?;
            conn.execute(
                &format!(
                    r"DELETE FROM sync_queue
                      WHERE {root_n} = ?1 OR {root_n} LIKE ?2
                         OR folder_root = ?3 OR folder_root LIKE ?4"
                ),
                params![norm, like, win, win_like],
            )?;
            Ok(())
        });
    }

    pub fn clear_stale_scanned_directories_for_folder(&mut self, folder_path: &str) {
        let norm = normalize_asset_path(folder_path);
        let like = prefix_like(&norm);
        let win = win_prefix(&norm);
        let win_like = win_prefix_like(&norm);
        let root_n = sql_norm_path("folder_root");
        let _ = self.tx(|conn| {
            conn.execute(
                &format!(
                    r"DELETE FROM scanned_directories
                      WHERE ({root_n} = ?1 OR {root_n} LIKE ?2 OR folder_root = ?3 OR folder_root LIKE ?4)
                        AND status IN ('scanning', 'interrupted', 'pending')
                        AND (item_count = 0 OR item_count IS NULL)"
                ),
                params![norm, like, win, win_like],
            )?;
            conn.execute(
                &format!(
                    r"DELETE FROM sync_queue
                      WHERE ({root_n} = ?1 OR {root_n} LIKE ?2 OR folder_root = ?3 OR folder_root LIKE ?4)
                        AND status IN ('queued', 'processing', 'pending')"
                ),
                params![norm, like, win, win_like],
            )?;
            Ok(())
        });
    }

    /// Drop the folder row and its sync queue immediately so remount starts at zero
    /// counts. Returns the normalized path for subsequent chunked index cleanup.
    pub fn detach_folder(&mut self, folder_id_or_path: &str) -> Option<String> {
        let folders = self.get_mounted_folders();
        let norm_target = normalize_asset_path(folder_id_or_path);
        let target = folders
            .iter()
            .find(|f| f.id == folder_id_or_path || normalize_asset_path(&f.path) == norm_target);
        let folder_path = target.map(|t| t.path.as_str()).unwrap_or(folder_id_or_path);
        let norm = normalize_asset_path(folder_path);
        if norm.is_empty() {
            return None;
        }
        let folder_id = target.map(|t| t.id.as_str()).unwrap_or(folder_id_or_path);
        let _ = self.tx(|conn| detach_folder_row(conn, folder_id, &norm));
        Some(norm)
    }

    /// Delete a bounded batch of assets (and scan rows once assets are gone) under
    /// a mounted-folder prefix. Releases between chunks so other DB users can run.
    /// Returns deleted asset ids and whether more rows remain.
    pub fn delete_index_chunk_for_prefix(
        &mut self,
        norm: &str,
        limit: usize,
    ) -> (Vec<String>, bool) {
        if norm.is_empty() || limit == 0 {
            return (vec![], false);
        }
        let limit = limit as i64;
        let result = self.tx(|conn| {
            let ids = collect_asset_ids_under_prefix(conn, norm, limit)?;
            if !ids.is_empty() {
                delete_assets_by_ids(conn, &ids)?;
                return Ok((ids, true));
            }
            let scans = delete_scans_under_prefix_chunk(conn, norm, limit)?;
            Ok((Vec::new(), scans > 0))
        });
        result.unwrap_or((vec![], false))
    }

    /// Assets that still belong to a currently mounted folder. Orphans left behind
    /// by an interrupted unmount are excluded so UI counts stay accurate.
    pub fn get_assets_in_mounted_folders(&self) -> Vec<AssetRecord> {
        let folders = self.get_mounted_folders();
        if folders.is_empty() {
            return vec![];
        }
        let prefixes: Vec<String> = folders
            .iter()
            .map(|f| normalize_asset_path(&f.path))
            .filter(|p| !p.is_empty())
            .collect();
        self.get_all_assets()
            .into_iter()
            .filter(|a| asset_belongs_to_any(&a.path, &a.dir_path, &prefixes))
            .collect()
    }

    pub fn purge_orphaned_asset_chunk(&mut self, limit: usize) -> Vec<String> {
        if limit == 0 {
            return vec![];
        }
        let folders = self.get_mounted_folders();
        let prefixes: Vec<String> = folders
            .iter()
            .map(|f| normalize_asset_path(&f.path))
            .filter(|p| !p.is_empty())
            .collect();
        let result = self.tx(|conn| {
            if prefixes.is_empty() {
                let mut stmt = conn.prepare("SELECT id FROM assets LIMIT ?1")?;
                let ids: Vec<String> = stmt
                    .query_map(params![limit as i64], |r| r.get(0))?
                    .filter_map(|x| x.ok())
                    .collect();
                drop(stmt);
                delete_assets_by_ids(conn, &ids)?;
                return Ok(ids);
            }
            let mut ids = Vec::new();
            let mut stmt = conn.prepare("SELECT id, path, dir_path FROM assets LIMIT ?1")?;
            // Walk a bounded window so this cannot pin the mutex on the whole table.
            let rows: Vec<(String, String, String)> = stmt
                .query_map(params![(limit as i64).saturating_mul(8)], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            for (id, path, dir_path) in rows {
                if !asset_belongs_to_any(&path, &dir_path, &prefixes) {
                    ids.push(id);
                    if ids.len() >= limit {
                        break;
                    }
                }
            }
            delete_assets_by_ids(conn, &ids)?;
            Ok(ids)
        });
        result.unwrap_or_default()
    }

    pub fn purge_orphan_scan_rows(&mut self) {
        let folders = self.get_mounted_folders();
        let prefixes: Vec<String> = folders
            .iter()
            .map(|f| normalize_asset_path(&f.path))
            .filter(|p| !p.is_empty())
            .collect();
        let _ = self.tx(|conn| {
            if prefixes.is_empty() {
                conn.execute("DELETE FROM scanned_directories", [])?;
                conn.execute("DELETE FROM sync_queue", [])?;
                return Ok(());
            }
            let mut stmt = conn.prepare("SELECT path, folder_root FROM scanned_directories")?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            for (path, root) in rows {
                if !asset_belongs_to_any(&path, &root, &prefixes) {
                    conn.execute(
                        "DELETE FROM scanned_directories WHERE path = ?1",
                        params![path],
                    )?;
                }
            }
            let mut qstmt = conn.prepare("SELECT id, folder_root FROM sync_queue")?;
            let qrows: Vec<(String, String)> = qstmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            drop(qstmt);
            for (id, root) in qrows {
                let nr = normalize_asset_path(&root);
                if !prefixes
                    .iter()
                    .any(|p| nr == *p || nr.starts_with(&format!("{p}/")))
                {
                    conn.execute("DELETE FROM sync_queue WHERE id = ?1", params![id])?;
                }
            }
            Ok(())
        });
    }

    pub fn is_folder_mounted(&self, folder_or_file_path: &str) -> bool {
        if folder_or_file_path.is_empty() {
            return false;
        }
        let norm = normalize_asset_path(folder_or_file_path);
        if norm.is_empty() {
            return false;
        }
        self.get_mounted_folders().iter().any(|f| {
            let nf = normalize_asset_path(&f.path);
            norm == nf
                || norm.starts_with(&(nf.clone() + "/"))
                || nf.starts_with(&(norm.clone() + "/"))
        })
    }

    pub fn check_hierarchy_conflict(&self, candidate_path: &str) -> Option<HierarchyConflict> {
        if candidate_path.is_empty() {
            return None;
        }
        let norm_c = normalize_asset_path(candidate_path);
        if norm_c.is_empty() {
            return None;
        }
        for f in self.get_mounted_folders() {
            let ne = normalize_asset_path(&f.path);
            if ne.is_empty() {
                continue;
            }
            if norm_c == ne {
                return Some(HierarchyConflict {
                    kind: "exact".into(),
                    existing_path: f.path.clone(),
                    existing_name: Some(f.name.clone()),
                    message: "This folder is already mounted in your library.".into(),
                });
            }
            if norm_c.starts_with(&(ne.clone() + "/")) {
                return Some(HierarchyConflict {
                    kind: "child_of_existing".into(),
                    existing_path: f.path.clone(),
                    existing_name: Some(f.name.clone()),
                    message: format!(
                        "Cannot mount \"{candidate_path}\" because its parent folder \"{}\" is already mounted.",
                        f.name
                    ),
                });
            }
            if ne.starts_with(&(norm_c.clone() + "/")) {
                return Some(HierarchyConflict {
                    kind: "parent_of_existing".into(),
                    existing_path: f.path.clone(),
                    existing_name: Some(f.name.clone()),
                    message: format!(
                        "Cannot mount \"{candidate_path}\" because the subfolder \"{}\" is already separately mounted. Unmount the subfolder first.",
                        f.name
                    ),
                });
            }
        }
        None
    }

    pub fn mark_unfinished_scans_as_interrupted(&mut self) {
        let _ = self.tx(|conn| {
            conn.execute(
                "UPDATE scanned_directories SET status = 'interrupted' WHERE status IN ('scanning', 'pending')",
                [],
            )?;
            conn.execute(
                "UPDATE folders SET status = 'interrupted' WHERE status = 'scanning'",
                [],
            )?;
            // Drop any leftover in-flight or queued rows from the previous process:
            // startup reconciliation re-discovers interrupted/delta directories
            // cleanly without duplicating tasks or leaving stale rows stuck in
            // 'processing'.
            conn.execute(
                "DELETE FROM sync_queue WHERE status IN ('queued', 'processing', 'pending')",
                [],
            )?;
            Ok(())
        });
    }

    pub fn get_scanned_directories_map(
        &self,
        folder_root: &str,
    ) -> HashMap<String, DirectoryScanRecord> {
        let norm = normalize_asset_path(folder_root);
        let mut map = HashMap::new();
        let mut stmt = match self.conn.prepare(
            "SELECT path, folder_root, mtime, last_scanned, status, item_count, error_message FROM scanned_directories WHERE folder_root = ?1",
        ) {
            Ok(s) => s,
            Err(_) => return map,
        };
        if let Ok(rows) = stmt.query_map(params![norm], row_to_scan) {
            for row in rows.flatten() {
                map.insert(row.path.clone(), row);
            }
        }
        map
    }

    pub fn get_interrupted_or_pending_directories(
        &self,
        folder_root: &str,
    ) -> Vec<DirectoryScanRecord> {
        let mut stmt = match self.conn.prepare(
            "SELECT path, folder_root, mtime, last_scanned, status, item_count, error_message FROM scanned_directories WHERE folder_root = ?1 AND status IN ('pending', 'scanning', 'interrupted', 'error')",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![normalize_asset_path(folder_root)], row_to_scan)
            .map(|r| r.filter_map(|x| x.ok()).collect())
            .unwrap_or_default()
    }

    pub fn record_directory_scan_start(
        &mut self,
        dir_path: &str,
        folder_root: &str,
        dir_mtime: i64,
    ) {
        let now = now_ms();
        let _ = self.conn.execute(
            r"INSERT INTO scanned_directories (path, folder_root, mtime, last_scanned, status, item_count, error_message)
              VALUES (?1,?2,?3,?4,'scanning',0,'')
              ON CONFLICT(path) DO UPDATE SET folder_root=excluded.folder_root, mtime=excluded.mtime, last_scanned=excluded.last_scanned, status='scanning'",
            params![normalize_asset_path(dir_path), normalize_asset_path(folder_root), dir_mtime, now],
        );
    }

    pub fn record_directory_scan_complete(
        &mut self,
        dir_path: &str,
        folder_root: &str,
        dir_mtime: i64,
        item_count: i64,
    ) {
        let now = now_ms();
        let _ = self.conn.execute(
            r"INSERT INTO scanned_directories (path, folder_root, mtime, last_scanned, status, item_count, error_message)
              VALUES (?1,?2,?3,?4,'completed',?5,'')
              ON CONFLICT(path) DO UPDATE SET folder_root=excluded.folder_root, mtime=excluded.mtime, last_scanned=excluded.last_scanned, status='completed', item_count=excluded.item_count, error_message=''",
            params![normalize_asset_path(dir_path), normalize_asset_path(folder_root), dir_mtime, now, item_count],
        );
    }

    pub fn record_directory_scan_interrupted(&mut self, dir_path: &str, folder_root: &str) {
        let now = now_ms();
        let _ = self.conn.execute(
            r"INSERT INTO scanned_directories (path, folder_root, mtime, last_scanned, status, item_count, error_message)
              VALUES (?1,?2,0,?3,'interrupted',0,'')
              ON CONFLICT(path) DO UPDATE SET status='interrupted', last_scanned=?3",
            params![normalize_asset_path(dir_path), normalize_asset_path(folder_root), now],
        );
    }

    #[allow(dead_code)]
    pub fn record_directory_scan_error(
        &mut self,
        dir_path: &str,
        folder_root: &str,
        error_message: &str,
    ) {
        let now = now_ms();
        let _ = self.conn.execute(
            r"INSERT INTO scanned_directories (path, folder_root, mtime, last_scanned, status, item_count, error_message)
              VALUES (?1,?2,0,?3,'error',0,?4)
              ON CONFLICT(path) DO UPDATE SET status='error', last_scanned=?3, error_message=?4",
            params![normalize_asset_path(dir_path), normalize_asset_path(folder_root), now, error_message],
        );
    }

    pub fn enqueue_batch_sync_tasks(&mut self, tasks: &[(String, String, String, i64)]) {
        let now = now_ms();
        let _ = self.tx(|conn| {
            for (folder_root, dir_path, task_type, priority) in tasks {
                let id = format!(
                    "{}::{}::{}",
                    normalize_asset_path(folder_root),
                    normalize_asset_path(dir_path),
                    task_type
                );
                conn.execute(
                    r"INSERT INTO sync_queue (id, folder_root, dir_path, task_type, priority, status, retry_count, created_at, updated_at, error_message)
                      VALUES (?1,?2,?3,?4,?5,'queued',0,?6,?6,'')
                      ON CONFLICT(id) DO UPDATE SET priority=excluded.priority, status=excluded.status, updated_at=excluded.updated_at",
                    params![id, folder_root, dir_path, task_type, priority, now],
                )?;
            }
            Ok(())
        });
    }

    pub fn get_next_queue_task(&self) -> Option<SyncQueueTask> {
        self.conn
            .query_row(
                "SELECT * FROM sync_queue WHERE status = 'queued' ORDER BY priority DESC, created_at ASC LIMIT 1",
                [],
                row_to_task,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn update_queue_task_status(&mut self, id: &str, status: &str, error: Option<&str>) {
        let now = now_ms();
        let _ = self.conn.execute(
            "UPDATE sync_queue SET status = ?1, updated_at = ?2, error_message = ?3 WHERE id = ?4",
            params![status, now, error.unwrap_or(""), id],
        );
    }

    pub fn clear_queue_for_folder(&mut self, folder_root: &str) {
        let norm = normalize_asset_path(folder_root);
        let like = prefix_like(&norm);
        let win = win_prefix(&norm);
        let win_like = win_prefix_like(&norm);
        let root_n = sql_norm_path("folder_root");
        let _ = self.conn.execute(
            &format!(
                r"DELETE FROM sync_queue
                  WHERE {root_n} = ?1 OR {root_n} LIKE ?2
                     OR folder_root = ?3 OR folder_root LIKE ?4"
            ),
            params![norm, like, win, win_like],
        );
    }

    pub fn get_queue_stats(&self) -> serde_json::Value {
        let row = self.conn.query_row(
            r"SELECT
                COALESCE(SUM(CASE WHEN status = 'queued' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN status = 'processing' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END),0)
              FROM sync_queue",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        );
        match row {
            Ok((q, p, c, f)) => {
                serde_json::json!({ "queued": q, "processing": p, "completed": c, "failed": f })
            }
            Err(_) => {
                serde_json::json!({ "queued": 0, "processing": 0, "completed": 0, "failed": 0 })
            }
        }
    }

    pub fn count_pending_queue_tasks_for_folder(&self, folder_root: &str) -> i64 {
        let norm = normalize_asset_path(folder_root);
        let root_n = sql_norm_path("folder_root");
        let sql = format!(
            "SELECT COUNT(*) FROM sync_queue WHERE (TRIM({root_n}, '/') = ?1 OR folder_root = ?2) AND status IN ('queued', 'processing')"
        );
        self.conn
            .query_row(&sql, params![norm, folder_root], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn count_assets_for_folder(&self, folder_path: &str) -> i64 {
        let norm = normalize_asset_path(folder_path);
        let like = prefix_like(&norm);
        let dir_n = sql_norm_path("dir_path");
        let path_n = sql_norm_path("path");
        let sql = format!(
            "SELECT COUNT(*) FROM assets WHERE TRIM({dir_n}, '/') = ?1 OR {dir_n} LIKE ?2 OR {path_n} LIKE ?2"
        );
        self.conn
            .query_row(&sql, params![norm, like], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn get_all_assets(&self) -> Vec<AssetRecord> {
        let mut stmt = match self.conn.prepare("SELECT * FROM assets") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map([], row_to_asset)
            .map(|r| r.filter_map(|x| x.ok()).collect())
            .unwrap_or_default()
    }

    pub fn get_asset_by_id(&self, id: &str) -> Option<AssetRecord> {
        self.conn
            .query_row(
                "SELECT * FROM assets WHERE id = ?1",
                params![id],
                row_to_asset,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn upsert_assets(&mut self, assets: &[AssetRecord]) {
        let now = now_ms();
        let _ = self.tx(|conn| {
            for a in assets {
                upsert_asset(conn, a, now)?;
            }
            Ok(())
        });
    }

    pub fn delete_asset_by_id(&mut self, id: &str) {
        let _ = self
            .conn
            .execute("DELETE FROM assets WHERE id = ?1", params![id]);
    }

    pub fn rename_asset(
        &mut self,
        old_id: &str,
        new_id: &str,
        new_name: &str,
        new_path: &str,
        new_extension: &str,
        new_category: &str,
        new_thumbnail_url: Option<&str>,
    ) -> Option<AssetRecord> {
        if self.get_asset_by_id(old_id).is_none() {
            return None;
        }
        let thumb = new_thumbnail_url.map(|s| s.to_string());
        let old = old_id.to_string();
        let new = new_id.to_string();
        let _ = self.tx(|conn| {
            if old != new {
                conn.execute("DELETE FROM assets WHERE id = ?1", params![new])?;
            }
            conn.execute(
                r"UPDATE assets SET id=?1, name=?2, path=?3, extension=?4, category=?5, thumbnail_url=COALESCE(?6, thumbnail_url) WHERE id=?7",
                params![new, new_name, new_path, new_extension, new_category, thumb, old],
            )?;
            Ok(())
        });
        self.get_asset_by_id(new_id)
    }

    pub fn update_asset_metadata(&mut self, id: &str, patch: &Value) {
        let Some(existing) = self.get_asset_by_id(id) else {
            return;
        };
        let tags = patch.get("tags").cloned().unwrap_or_else(|| {
            serde_json::to_value(&existing.tags).unwrap_or(Value::Array(vec![]))
        });
        let rating = patch
            .get("rating")
            .and_then(|v| v.as_i64())
            .unwrap_or(existing.rating);
        let color = patch
            .get("colorLabel")
            .and_then(|v| v.as_str())
            .unwrap_or(if existing.color_label.is_empty() {
                "none"
            } else {
                &existing.color_label
            })
            .to_string();
        let favorite = patch
            .get("favorite")
            .and_then(|v| v.as_bool())
            .unwrap_or(existing.favorite);
        let mut merged = existing
            .metadata
            .clone()
            .unwrap_or(Value::Object(Default::default()));
        if let Some(Value::Object(extra)) = patch.get("metadata") {
            if let Value::Object(base) = &mut merged {
                for (k, v) in extra {
                    base.insert(k.clone(), v.clone());
                }
            }
        }
        let _ = self.conn.execute(
            "UPDATE assets SET tags=COALESCE(?1, tags), rating=COALESCE(?2, rating), color_label=COALESCE(?3, color_label), favorite=COALESCE(?4, favorite), metadata=COALESCE(?5, metadata) WHERE id=?6",
            params![
                tags.to_string(),
                rating,
                color,
                if favorite { 1 } else { 0 },
                merged.to_string(),
                id
            ],
        );
    }

    /// Shallow-merge nested objects (model3D / image / video / audio / custom)
    /// so a thumbnail sidecar write cannot wipe tags or inspector fields.
    pub fn merge_asset_metadata(&mut self, id: &str, patch: &Value) -> Option<Value> {
        let existing = self.get_asset_by_id(id)?;
        let mut merged = existing
            .metadata
            .unwrap_or_else(|| Value::Object(Default::default()));
        merge_json_objects(&mut merged, patch);
        let _ = self.conn.execute(
            "UPDATE assets SET metadata = ?1 WHERE id = ?2",
            params![merged.to_string(), id],
        );
        Some(merged)
    }

    pub fn update_asset_thumbnail(
        &mut self,
        id: &str,
        thumbnail_url: &str,
        thumbnail_status: &str,
        thumbnail_mtime: i64,
        is_custom: bool,
        content_hash: &str,
    ) {
        let _ = self.conn.execute(
            r"UPDATE assets SET
                thumbnail_url = ?1,
                thumbnail_status = ?2,
                thumbnail_mtime = ?3,
                is_custom_thumbnail = ?4,
                content_hash = CASE WHEN ?5 != '' THEN ?5 ELSE content_hash END
              WHERE id = ?6",
            params![
                thumbnail_url,
                thumbnail_status,
                thumbnail_mtime,
                if is_custom { 1 } else { 0 },
                content_hash,
                id
            ],
        );
    }

    pub fn update_asset_content_hash(&mut self, id: &str, content_hash: &str) {
        let _ = self.conn.execute(
            "UPDATE assets SET content_hash = ?1 WHERE id = ?2",
            params![content_hash, id],
        );
    }

    pub fn invalidate_asset_thumbnail(&mut self, id: &str) {
        let _ = self.conn.execute(
            "UPDATE assets SET thumbnail_url = NULL, thumbnail_status = 'pending', thumbnail_mtime = 0 WHERE id = ?1 AND is_custom_thumbnail = 0",
            params![id],
        );
    }

    pub fn update_asset_stats(&mut self, updates: &[(String, i64, i64, i64, bool)]) {
        if updates.is_empty() {
            return;
        }
        let _ = self.tx(|conn| {
            for (id, size, modified_at, created_at, invalidate) in updates {
                conn.execute(
                    "UPDATE assets SET size=?1, modified_at=?2, created_at=?3 WHERE id=?4",
                    params![size, modified_at, created_at, id],
                )?;
                if *invalidate {
                    conn.execute(
                        "UPDATE assets SET thumbnail_url = NULL, thumbnail_status = 'pending', thumbnail_mtime = 0 WHERE id = ?1 AND is_custom_thumbnail = 0",
                        params![id],
                    )?;
                }
            }
            Ok(())
        });
    }

    pub fn reconcile_directory_delta(
        &mut self,
        dir_path: &str,
        folder_root: &str,
        scanned_items: &[AssetRecord],
        dir_mtime: i64,
    ) -> DirDelta {
        let norm_dir = normalize_asset_path(dir_path);
        let norm_root = normalize_asset_path(folder_root);
        let dir_win = dir_path
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string();
        let now = now_ms();
        self.log(&format!(
            "Starting reconcileDirectoryDelta for {dir_path} with {} items",
            scanned_items.len()
        ));

        let result = self.tx(|conn| {
            let mut added = Vec::new();
            let mut updated = Vec::new();
            let mut deleted_ids = Vec::new();
            let mut all_in_dir = Vec::new();

            let mut stmt = conn.prepare(
                r"SELECT * FROM assets
                  WHERE TRIM(LOWER(REPLACE(dir_path, CHAR(92), '/')), '/') = ?1
                     OR dir_path = ?2 OR dir_path = ?3",
            )?;
            let existing_rows: Vec<AssetRecord> = stmt
                .query_map(params![norm_dir, dir_path, dir_win], row_to_asset)?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);

            let mut by_path: HashMap<String, AssetRecord> = HashMap::new();
            let mut by_id: HashMap<String, AssetRecord> = HashMap::new();
            for r in existing_rows {
                by_path.insert(r.path.replace('\\', "/").to_lowercase(), r.clone());
                by_id.insert(r.id.clone(), r);
            }

            let mut seen_paths = HashSet::new();
            let mut seen_ids = HashSet::new();

            for disk in scanned_items {
                let disk_path_norm = disk.path.replace('\\', "/").to_lowercase();
                if seen_ids.contains(&disk.id) || seen_paths.contains(&disk_path_norm) {
                    continue;
                }
                seen_paths.insert(disk_path_norm.clone());
                seen_ids.insert(disk.id.clone());

                let db_record = by_path.get(&disk_path_norm).or_else(|| by_id.get(&disk.id));
                if db_record.is_none() {
                    let mut new_asset = disk.clone();
                    if new_asset.created_at == 0 {
                        new_asset.created_at = now;
                    }
                    if new_asset.modified_at == 0 {
                        new_asset.modified_at = now;
                    }
                    if new_asset.thumbnail_status.is_empty() {
                        new_asset.thumbnail_status = "none".into();
                    }
                    upsert_asset(conn, &new_asset, now)?;
                    added.push(new_asset.clone());
                    all_in_dir.push(new_asset);
                } else {
                    let db_record = db_record.unwrap();
                    let size_changed = db_record.size != disk.size;
                    let time_changed = (db_record.modified_at - disk.modified_at).abs() > 1000;
                    if size_changed || time_changed {
                        let is_media = is_media_cat(&disk.category) || is_media_cat(&db_record.category);
                        let should_invalidate = is_media && !db_record.is_custom_thumbnail;
                        conn.execute(
                            "UPDATE assets SET size=?1, modified_at=?2, created_at=?3 WHERE id=?4",
                            params![
                                disk.size,
                                disk.modified_at,
                                if disk.created_at > 0 { disk.created_at } else { db_record.created_at },
                                db_record.id
                            ],
                        )?;
                        if should_invalidate {
                            conn.execute(
                                "UPDATE assets SET thumbnail_url = NULL, thumbnail_status = 'pending', thumbnail_mtime = 0 WHERE id = ?1 AND is_custom_thumbnail = 0",
                                params![db_record.id],
                            )?;
                        }
                        let mut u = db_record.clone();
                        u.name = disk.name.clone();
                        u.path = disk.path.clone();
                        u.dir_path = disk.dir_path.clone();
                        u.extension = disk.extension.clone();
                        u.size = disk.size;
                        u.modified_at = disk.modified_at;
                        u.category = disk.category.clone();
                        if should_invalidate {
                            u.thumbnail_url = None;
                            u.thumbnail_status = "pending".into();
                            u.thumbnail_mtime = 0;
                        }
                        updated.push(u.clone());
                        all_in_dir.push(u);
                    } else {
                        all_in_dir.push(db_record.clone());
                    }
                }
            }

            for (p_norm, rec) in &by_path {
                if !seen_paths.contains(p_norm) && !seen_ids.contains(&rec.id) {
                    deleted_ids.push(rec.id.clone());
                    conn.execute("DELETE FROM assets WHERE id = ?1", params![rec.id])?;
                }
            }

            conn.execute(
                r"INSERT INTO scanned_directories (path, folder_root, mtime, last_scanned, status, item_count, error_message)
                  VALUES (?1,?2,?3,?4,'completed',?5,'')
                  ON CONFLICT(path) DO UPDATE SET folder_root=excluded.folder_root, mtime=excluded.mtime, last_scanned=excluded.last_scanned, status='completed', item_count=excluded.item_count, error_message=''",
                params![norm_dir, norm_root, dir_mtime, now, scanned_items.len() as i64],
            )?;

            Ok(DirDelta {
                added,
                updated,
                deleted_ids,
                all_in_dir,
            })
        });

        match result {
            Ok(d) => d,
            Err(e) => {
                self.log(&format!(
                    "CRITICAL: Reconcile directory error for {dir_path}: {e}"
                ));
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.app_data_path.join("reconcile-errors.log"))
                    .and_then(|mut f| {
                        use std::io::Write;
                        f.write_all(
                            format!("{} ERROR: {dir_path}: {e}\n", chrono_like()).as_bytes(),
                        )
                    });
                DirDelta::default()
            }
        }
    }

    pub fn delete_directories_and_assets(&mut self, deleted_dir_paths: &[String]) -> Vec<String> {
        if deleted_dir_paths.is_empty() {
            return vec![];
        }
        let result = self.tx(|conn| {
            let mut deleted = Vec::new();
            for raw in deleted_dir_paths {
                let norm = normalize_asset_path(raw);
                let like = format!("{norm}/%");
                let win = raw.replace('/', "\\").to_lowercase();
                let win_like = format!("{win}\\%");
                let mut stmt = conn.prepare(
                    "SELECT id FROM assets WHERE path LIKE ?1 OR dir_path LIKE ?1 OR path LIKE ?2 OR dir_path LIKE ?2",
                )?;
                let ids: Vec<String> = stmt
                    .query_map(params![like, win_like], |r| r.get(0))?
                    .filter_map(|x| x.ok())
                    .collect();
                drop(stmt);
                for id in ids {
                    conn.execute("DELETE FROM assets WHERE id = ?1", params![id])?;
                    deleted.push(id);
                }
                conn.execute("DELETE FROM scanned_directories WHERE path = ?1", params![norm])?;
                conn.execute("DELETE FROM scanned_directories WHERE path LIKE ?1", params![like])?;
            }
            Ok(deleted)
        });
        result.unwrap_or_default()
    }

    pub fn update_folder_usn_and_stats(
        &mut self,
        folder_path: &str,
        usn_journal_id: &str,
        last_known_usn: &str,
        folder_mtime: i64,
    ) -> (i64, i64) {
        let norm = normalize_asset_path(folder_path);
        let like = format!("{norm}/%");
        let dir_n = sql_norm_path("dir_path");
        let path_n = sql_norm_path("path");
        let stats_sql = format!(
            r"SELECT COUNT(*) as count, COALESCE(SUM(size), 0) as total_size
              FROM assets
              WHERE TRIM({dir_n}, '/') = ?1
                 OR {dir_n} LIKE ?2
                 OR {path_n} LIKE ?2"
        );
        let stats = self.conn.query_row(
            &stats_sql,
            params![norm, like],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        );
        let (count, size) = stats.unwrap_or((0, 0));
        let now = now_ms();
        let _ = self.conn.execute(
            r"UPDATE folders SET
                asset_count = ?1, size_bytes = ?2, last_scanned = ?3, last_known_mtime = ?4, status = 'idle',
                usn_journal_id = CASE WHEN ?5 != '' THEN ?5 ELSE usn_journal_id END,
                last_known_usn = CASE WHEN ?6 != '' THEN ?6 ELSE last_known_usn END,
                scan_progress = 100, scanned_dirs = total_dirs
              WHERE TRIM(LOWER(REPLACE(path, CHAR(92), '/')), '/') = ?7 OR path = ?8 OR id = ?8",
            params![count, size, now, folder_mtime, usn_journal_id, last_known_usn, norm, folder_path],
        );
        (count, size)
    }

    pub fn clear_database(&mut self) -> rusqlite::Result<()> {
        self.tx(|conn| {
            conn.execute_batch(
                "DELETE FROM assets; DELETE FROM folders; DELETE FROM scanned_directories; DELETE FROM sync_queue;",
            )
        })?;
        // Checkpoint is enough to reclaim WAL pages without the exclusive VACUUM
        // that freezes every other DB reader (and the UI) for large libraries.
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&mut self, key: &str, value: &str) {
        let _ = self.conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    pub fn close(&mut self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
    }
}

pub(crate) const CLEANUP_CHUNK: usize = 400;

fn prefix_like(norm: &str) -> String {
    format!("{norm}/%")
}

fn merge_json_objects(base: &mut Value, patch: &Value) {
    let Some(patch_map) = patch.as_object() else {
        *base = patch.clone();
        return;
    };
    let Some(base_map) = base.as_object_mut() else {
        *base = patch.clone();
        return;
    };
    for (k, v) in patch_map {
        if v.is_object() && base_map.get(k).map(|e| e.is_object()).unwrap_or(false) {
            merge_json_objects(base_map.get_mut(k).unwrap(), v);
        } else {
            base_map.insert(k.clone(), v.clone());
        }
    }
}

fn win_prefix(norm: &str) -> String {
    norm.replace('/', "\\")
}

fn win_prefix_like(norm: &str) -> String {
    format!("{}\\%", win_prefix(norm))
}

/// SQLite `'\\'` is two backslash characters, so Windows paths never matched.
/// CHAR(92) is a real `\` and we also match the native prefix as a fallback.
fn sql_norm_path(column: &str) -> String {
    format!("LOWER(REPLACE({column}, CHAR(92), '/'))")
}

fn detach_folder_row(conn: &Connection, folder_id: &str, norm: &str) -> rusqlite::Result<()> {
    let like = prefix_like(norm);
    let win = win_prefix(norm);
    conn.execute(
        r"DELETE FROM folders
          WHERE id = ?1
             OR LOWER(REPLACE(path, CHAR(92), '/')) = ?2
             OR TRIM(LOWER(REPLACE(path, CHAR(92), '/')), '/') = ?2
             OR path = ?3",
        params![folder_id, norm, win],
    )?;
    conn.execute(
        &format!(
            r"DELETE FROM sync_queue
              WHERE {root} = ?1
                 OR {root} LIKE ?2
                 OR folder_root = ?3
                 OR folder_root LIKE ?4",
            root = sql_norm_path("folder_root")
        ),
        params![norm, like, win, win_prefix_like(norm)],
    )?;
    Ok(())
}

fn collect_asset_ids_under_prefix(
    conn: &Connection,
    norm: &str,
    limit: i64,
) -> rusqlite::Result<Vec<String>> {
    let like = prefix_like(norm);
    let win = win_prefix(norm);
    let win_like = win_prefix_like(norm);
    let dir_n = sql_norm_path("dir_path");
    let path_n = sql_norm_path("path");
    let sql = format!(
        r"SELECT id FROM assets
          WHERE {dir_n} = ?1 OR {dir_n} LIKE ?2
             OR {path_n} = ?1 OR {path_n} LIKE ?2
             OR dir_path = ?3 OR dir_path LIKE ?4
             OR path = ?3 OR path LIKE ?4
          LIMIT ?5"
    );
    let mut stmt = conn.prepare(&sql)?;
    let ids = stmt
        .query_map(params![norm, like, win, win_like, limit], |r| r.get(0))?
        .filter_map(|x| x.ok())
        .collect();
    Ok(ids)
}

fn delete_assets_by_ids(conn: &Connection, ids: &[String]) -> rusqlite::Result<()> {
    for id in ids {
        conn.execute("DELETE FROM assets WHERE id = ?1", params![id])?;
    }
    Ok(())
}

fn delete_scans_under_prefix_chunk(
    conn: &Connection,
    norm: &str,
    limit: i64,
) -> rusqlite::Result<i64> {
    let like = prefix_like(norm);
    let win = win_prefix(norm);
    let win_like = win_prefix_like(norm);
    let root_n = sql_norm_path("folder_root");
    let path_n = sql_norm_path("path");
    conn.execute(
        &format!(
            r"DELETE FROM scanned_directories WHERE rowid IN (
                SELECT rowid FROM scanned_directories
                WHERE {root_n} = ?1 OR {root_n} LIKE ?2
                   OR {path_n} = ?1 OR {path_n} LIKE ?2
                   OR folder_root = ?3 OR folder_root LIKE ?4
                   OR path = ?3 OR path LIKE ?4
                LIMIT ?5
              )"
        ),
        params![norm, like, win, win_like, limit],
    )?;
    Ok(conn.changes() as i64)
}

fn asset_belongs_to_any(path: &str, dir_path: &str, prefixes: &[String]) -> bool {
    let p = normalize_asset_path(path);
    let d = normalize_asset_path(dir_path);
    prefixes.iter().any(|n| {
        p == *n || p.starts_with(&format!("{n}/")) || d == *n || d.starts_with(&format!("{n}/"))
    })
}

fn upsert_asset(conn: &Connection, a: &AssetRecord, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        r"INSERT INTO assets (
            id, name, path, dir_path, extension, size, created_at, modified_at,
            category, thumbnail_url, thumbnail_status, thumbnail_mtime, is_custom_thumbnail, content_hash,
            tags, rating, color_label, favorite, metadata, indexed_at
          ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)
          ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            path = excluded.path,
            dir_path = excluded.dir_path,
            extension = excluded.extension,
            size = excluded.size,
            created_at = CASE WHEN assets.created_at > 0 THEN assets.created_at ELSE excluded.created_at END,
            modified_at = excluded.modified_at,
            category = excluded.category,
            thumbnail_url = CASE
              WHEN assets.is_custom_thumbnail = 1 THEN assets.thumbnail_url
              WHEN excluded.modified_at > assets.thumbnail_mtime AND (excluded.category = '3d' OR excluded.category = 'video') AND (excluded.content_hash = '' OR excluded.content_hash != assets.content_hash) THEN NULL
              ELSE COALESCE(excluded.thumbnail_url, assets.thumbnail_url)
            END,
            thumbnail_status = CASE
              WHEN assets.is_custom_thumbnail = 1 THEN assets.thumbnail_status
              WHEN excluded.modified_at > assets.thumbnail_mtime AND (excluded.category = '3d' OR excluded.category = 'video') AND (excluded.content_hash = '' OR excluded.content_hash != assets.content_hash) THEN 'pending'
              WHEN excluded.thumbnail_status != 'none' THEN excluded.thumbnail_status
              ELSE assets.thumbnail_status
            END,
            thumbnail_mtime = CASE
              WHEN assets.is_custom_thumbnail = 1 THEN assets.thumbnail_mtime
              WHEN excluded.modified_at > assets.thumbnail_mtime AND (excluded.category = '3d' OR excluded.category = 'video') AND (excluded.content_hash = '' OR excluded.content_hash != assets.content_hash) THEN 0
              ELSE COALESCE(NULLIF(excluded.thumbnail_mtime, 0), assets.thumbnail_mtime)
            END,
            content_hash = CASE WHEN excluded.content_hash != '' THEN excluded.content_hash ELSE assets.content_hash END,
            indexed_at = excluded.indexed_at",
        params![
            a.id,
            a.name,
            a.path,
            a.dir_path,
            a.extension,
            a.size,
            a.created_at,
            a.modified_at,
            a.category,
            a.thumbnail_url,
            a.thumbnail_status,
            a.thumbnail_mtime,
            if a.is_custom_thumbnail { 1 } else { 0 },
            a.content_hash.clone().unwrap_or_default(),
            serde_json::to_string(&a.tags).unwrap_or_else(|_| "[]".into()),
            a.rating,
            if a.color_label.is_empty() { "none".into() } else { a.color_label.clone() },
            if a.favorite { 1 } else { 0 },
            a.metadata
                .as_ref()
                .map(|m| m.to_string())
                .unwrap_or_else(|| "{}".into()),
            now
        ],
    )?;
    Ok(())
}

fn row_to_folder(row: &Row) -> rusqlite::Result<LibraryFolderRecord> {
    Ok(LibraryFolderRecord {
        id: row.get("id")?,
        path: row.get("path")?,
        name: row.get("name")?,
        asset_count: row.get::<_, i64>("asset_count").unwrap_or(0),
        size_bytes: row.get::<_, i64>("size_bytes").unwrap_or(0),
        watch: row.get::<_, i64>("watch").unwrap_or(1) != 0,
        last_scanned: {
            let v: i64 = row.get("last_scanned").unwrap_or(0);
            if v == 0 {
                None
            } else {
                Some(v)
            }
        },
        last_known_mtime: {
            let v: i64 = row.get("last_known_mtime").unwrap_or(0);
            if v == 0 {
                None
            } else {
                Some(v)
            }
        },
        status: row
            .get::<_, String>("status")
            .unwrap_or_else(|_| "idle".into()),
        usn_journal_id: row.get::<_, String>("usn_journal_id").unwrap_or_default(),
        last_known_usn: row.get::<_, String>("last_known_usn").unwrap_or_default(),
        scan_progress: row.get::<_, f64>("scan_progress").unwrap_or(0.0),
        total_dirs: row.get::<_, i64>("total_dirs").unwrap_or(0),
        scanned_dirs: row.get::<_, i64>("scanned_dirs").unwrap_or(0),
    })
}

fn row_to_asset(row: &Row) -> rusqlite::Result<AssetRecord> {
    let tags_s: String = row.get("tags").unwrap_or_else(|_| "[]".into());
    let tags: Vec<String> = serde_json::from_str(&tags_s).unwrap_or_default();
    let meta_s: String = row.get("metadata").unwrap_or_else(|_| "{}".into());
    let metadata: Option<Value> = serde_json::from_str(&meta_s).ok();
    let thumb: Option<String> = row.get("thumbnail_url").ok();
    Ok(AssetRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        path: row.get("path")?,
        dir_path: row.get("dir_path")?,
        extension: row.get("extension")?,
        size: row.get::<_, i64>("size").unwrap_or(0),
        created_at: row.get::<_, i64>("created_at").unwrap_or(0),
        modified_at: row.get::<_, i64>("modified_at").unwrap_or(0),
        category: row.get("category")?,
        thumbnail_url: thumb.filter(|s| !s.is_empty()),
        thumbnail_status: row
            .get::<_, String>("thumbnail_status")
            .unwrap_or_else(|_| "none".into()),
        thumbnail_mtime: row.get::<_, i64>("thumbnail_mtime").unwrap_or(0),
        is_custom_thumbnail: row.get::<_, i64>("is_custom_thumbnail").unwrap_or(0) != 0,
        content_hash: row
            .get::<_, String>("content_hash")
            .ok()
            .filter(|s| !s.is_empty()),
        tags,
        rating: row.get::<_, i64>("rating").unwrap_or(0),
        color_label: row
            .get::<_, String>("color_label")
            .unwrap_or_else(|_| "none".into()),
        favorite: row.get::<_, i64>("favorite").unwrap_or(0) != 0,
        metadata,
    })
}

fn row_to_scan(row: &Row) -> rusqlite::Result<DirectoryScanRecord> {
    Ok(DirectoryScanRecord {
        path: row.get(0)?,
        folder_root: row.get(1)?,
        mtime: row.get(2)?,
        last_scanned: row.get(3)?,
        status: row.get(4)?,
        item_count: row.get(5).unwrap_or(0),
        error_message: row.get::<_, String>(6).ok().filter(|s| !s.is_empty()),
    })
}

fn row_to_task(row: &Row) -> rusqlite::Result<SyncQueueTask> {
    Ok(SyncQueueTask {
        id: row.get("id")?,
        folder_root: row.get("folder_root")?,
        dir_path: row.get("dir_path")?,
        task_type: row.get("task_type")?,
        priority: row.get("priority").unwrap_or(0),
        status: row.get("status")?,
        retry_count: row.get("retry_count").unwrap_or(0),
        created_at: row.get("created_at").unwrap_or(0),
        updated_at: row.get("updated_at").unwrap_or(0),
        error_message: row
            .get::<_, String>("error_message")
            .ok()
            .filter(|s| !s.is_empty()),
    })
}

fn is_busy(e: &rusqlite::Error) -> bool {
    let s = e.to_string().to_lowercase();
    s.contains("locked") || s.contains("busy")
}

fn is_media_cat(c: &str) -> bool {
    matches!(c, "3d" | "video" | "image" | "audio")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

const MAX_DEBUG_LOG_BYTES: u64 = 256 * 1024;

pub(crate) fn append_bounded_log(path: &Path, line: &str) {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len().saturating_add(line.len() as u64) > MAX_DEBUG_LOG_BYTES {
            let backup = path.with_extension("1.log");
            let _ = std::fs::remove_file(&backup);
            if std::fs::rename(path, &backup).is_err() {
                if let Ok(file) = std::fs::OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(path)
                {
                    let _ = file.set_len(0);
                }
            }
        }
    }
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(line.as_bytes())
        });
}

fn chrono_like() -> String {
    let ms = now_ms();
    format!("{ms}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(label: &str) -> (AssetDatabase, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "nexus-db-test-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let db = AssetDatabase::open(&dir).expect("open temp db");
        (db, dir)
    }

    fn sample_folder(path: &str, status: &str) -> LibraryFolderRecord {
        LibraryFolderRecord {
            id: format!("folder-{}", now_ms()),
            path: path.to_string(),
            name: "Assets".to_string(),
            asset_count: 0,
            size_bytes: 0,
            watch: true,
            last_scanned: None,
            last_known_mtime: None,
            status: status.to_string(),
            usn_journal_id: String::new(),
            last_known_usn: String::new(),
            scan_progress: 0.0,
            total_dirs: 0,
            scanned_dirs: 0,
        }
    }

    #[test]
    fn windows_paths_match_queue_and_folder_updates() {
        let (mut db, dir) = temp_db("winpaths");
        let win_path = r"C:\Users\Tester\Assets";
        let slash_path = "c:/users/tester/assets/";

        db.upsert_folder(&sample_folder(win_path, "scanning"));
        db.enqueue_batch_sync_tasks(&[
            (
                win_path.to_string(),
                r"C:\Users\Tester\Assets\SubA".to_string(),
                "directory_scan".to_string(),
                3,
            ),
            (
                win_path.to_string(),
                r"C:\Users\Tester\Assets\SubB".to_string(),
                "directory_scan".to_string(),
                3,
            ),
        ]);

        assert_eq!(db.count_pending_queue_tasks_for_folder(win_path), 2);
        assert_eq!(db.count_pending_queue_tasks_for_folder(slash_path), 2);

        db.update_folder_progress(slash_path, 50.0, 1, 2, "scanning");
        let fetched = db.get_folder_by_path(slash_path).expect("folder found");
        assert_eq!(fetched.scan_progress, 50.0);
        assert_eq!(fetched.scanned_dirs, 1);
        assert_eq!(fetched.total_dirs, 2);

        db.clear_stale_scanned_directories_for_folder(win_path);
        assert_eq!(db.count_pending_queue_tasks_for_folder(win_path), 0);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_mounted_folders_does_not_clobber_completed_scan() {
        let (mut db, dir) = temp_db("noclopper");
        let win_path = r"C:\Users\Tester\Finished";

        let mut folder = sample_folder(win_path, "scanning");
        db.upsert_folder(&folder);
        db.update_folder_progress(win_path, 100.0, 12, 12, "idle");
        db.update_folder_usn_and_stats(win_path, "j1", "u1", now_ms());

        // Simulate a stale frontend `saveMountedFolders` arriving AFTER scan finished.
        folder.status = "scanning".to_string();
        folder.scan_progress = 0.0;
        folder.total_dirs = 0;
        folder.scanned_dirs = 0;
        db.save_mounted_folders(&[folder]);

        let fetched = db.get_folder_by_path(win_path).expect("folder found");
        assert_eq!(fetched.status, "idle");
        assert_eq!(fetched.scan_progress, 100.0);
        assert_eq!(fetched.total_dirs, 12);
        assert_eq!(fetched.scanned_dirs, 12);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_recovery_clears_inflight_queue_tasks() {
        let (mut db, dir) = temp_db("restart");
        let win_path = r"C:\Users\Tester\Interrupted";
        db.upsert_folder(&sample_folder(win_path, "scanning"));
        db.enqueue_batch_sync_tasks(&[(
            win_path.to_string(),
            r"C:\Users\Tester\Interrupted\Dir1".to_string(),
            "directory_scan".to_string(),
            3,
        )]);
        let task = db.get_next_queue_task().expect("task exists");
        db.update_queue_task_status(&task.id, "processing", None);

        db.mark_unfinished_scans_as_interrupted();

        let folder = db.get_folder_by_path(win_path).expect("folder found");
        assert_eq!(folder.status, "interrupted");
        assert_eq!(db.count_pending_queue_tasks_for_folder(win_path), 0);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
