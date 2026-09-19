use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir
        .parent()
        .expect("src-tauri is not at repo root");
    ensure_llama_vendor(repo_root);
    ensure_ffmpeg_vendor(repo_root);
    ensure_preview_dll(&manifest_dir, repo_root);
    // `cargo check` and debug builds do not create the frontend bundle or ship
    // generated sidecars. Keep those release-only resources out of Tauri's
    // validation so a fresh clone (and CI) can compile without running Vite.
    skip_release_resource_copy_in_debug();
    tauri_build::build();
}

fn skip_release_resource_copy_in_debug() {
    if std::env::var("PROFILE").ok().as_deref() == Some("release") {
        return;
    }
    let patch = serde_json::json!({
        "bundle": {
            "resources": {
            "../vendor/llama-runtime-gpu": serde_json::Value::Null,
            "../vendor/ffmpeg": serde_json::Value::Null,
            "../dist": serde_json::Value::Null,
            "resources/Nexus3DPreviewHandler.dll": serde_json::Value::Null
            }
        }
    });
    let merged = match std::env::var("TAURI_CONFIG") {
        Ok(raw) if !raw.trim().is_empty() => {
            let mut value: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}));
            merge_json(&mut value, &patch);
            value
        }
        _ => patch,
    };
    std::env::set_var("TAURI_CONFIG", merged.to_string());
}

fn merge_json(target: &mut serde_json::Value, patch: &serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(base), serde_json::Value::Object(over)) => {
            for (key, value) in over {
                if value.is_null() {
                    base.insert(key.clone(), serde_json::Value::Null);
                } else {
                    merge_json(
                        base.entry(key.clone()).or_insert(serde_json::json!({})),
                        value,
                    );
                }
            }
        }
        (slot, value) => *slot = value.clone(),
    }
}

fn ensure_llama_vendor(repo_root: &Path) {
    let dir = repo_root.join("vendor").join("llama-runtime-gpu");
    if !dir.exists() {
        let _ = fs::create_dir_all(&dir);
    }
}

fn ensure_ffmpeg_vendor(repo_root: &Path) {
    let dir = repo_root.join("vendor").join("ffmpeg");
    if !dir.exists() {
        let _ = fs::create_dir_all(&dir);
    }
}

fn is_nonempty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn ensure_preview_dll(manifest_dir: &Path, repo_root: &Path) {
    let dest = manifest_dir
        .join("resources")
        .join("Nexus3DPreviewHandler.dll");
    let release = std::env::var("PROFILE").ok().as_deref() == Some("release");
    let mut candidates = Vec::new();
    if release {
        candidates.push(repo_root.join("target/release/nexus3d_preview_handler.dll"));
    }
    candidates.push(repo_root.join("target/debug/nexus3d_preview_handler.dll"));
    candidates.push(repo_root.join("target/release/nexus3d_preview_handler.dll"));

    let src = candidates.iter().find(|p| is_nonempty_file(p));
    if let Some(src) = src {
        let dest_mtime = fs::metadata(&dest).and_then(|m| m.modified()).ok();
        let src_mtime = fs::metadata(src).and_then(|m| m.modified()).ok();
        let dest_stale = match (src_mtime, dest_mtime) {
            (Some(s), Some(d)) => s > d || !is_nonempty_file(&dest),
            _ => !is_nonempty_file(&dest),
        };
        if dest_stale {
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::copy(src, &dest).is_ok() {
                println!(
                    "cargo:warning=refreshed Nexus3DPreviewHandler.dll from {}",
                    src.display()
                );
                return;
            }
        } else {
            return;
        }
    }

    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if !dest.is_file() {
        let _ = fs::write(&dest, []);
        println!(
            "cargo:warning=Nexus3DPreviewHandler.dll is not built yet; wrote a placeholder so Tauri can compile. `npm run dev` or `npm run build` produces the real Explorer preview DLL."
        );
    }
}
