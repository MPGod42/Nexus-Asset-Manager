mod ai;
mod app;
mod asset;
mod library;
mod media;
mod preview;
mod thumbnail;
mod viewport;

pub use ai::*;
pub use app::*;
pub use asset::*;
pub use library::*;
pub use media::*;
pub use preview::*;
pub use thumbnail::*;
pub use viewport::*;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::ai::manager::AIManager;
use crate::database::AssetDatabase;
use crate::sync::SyncEngine;

pub struct AppState {
    pub data_dir: PathBuf,
    pub db: Arc<Mutex<AssetDatabase>>,
    pub sync: Arc<SyncEngine>,
    pub ai: Arc<AIManager>,
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
