use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn write(message: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("{secs} {message}\n");
    for path in log_paths() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

fn log_paths() -> Vec<PathBuf> {
    let pid = std::process::id();
    let mut paths = vec![
        std::env::temp_dir().join("Nexus3DPreviewHandler.log"),
        std::env::temp_dir().join(format!("Nexus3DPreview-{pid}.log")),
        std::env::temp_dir()
            .join("Low")
            .join(format!("Nexus3DPreview-{pid}.log")),
    ];
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        paths.push(
            base.join("NexusAssetManager")
                .join("Nexus3DPreviewHandler.log"),
        );
    }
    paths
}
