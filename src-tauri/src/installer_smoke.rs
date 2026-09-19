//! Narrow, non-interactive checks used by the release-installer smoke harness.
//!
//! This deliberately creates files only below the directory supplied by the
//! harness. It neither opens a Tauri window nor changes Explorer registration.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

pub fn handle_cli() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--installer-smoke-test")) {
        return;
    }

    let Some(root) = args.next().map(PathBuf::from) else {
        eprintln!("--installer-smoke-test requires a writable test directory");
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("--installer-smoke-test accepts exactly one test directory");
        std::process::exit(2);
    }

    match run(&root) {
        Ok(()) => {
            println!("Nexus installer smoke test passed");
            std::process::exit(0);
        }
        Err(error) => {
            eprintln!("Nexus installer smoke test failed: {error}");
            std::process::exit(1);
        }
    }
}

fn run(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("create test directory: {e}"))?;
    let exe_dir = std::env::current_exe()
        .map_err(|e| format!("find executable: {e}"))?
        .parent()
        .map(Path::to_path_buf)
        .ok_or("executable has no parent directory")?;

    for resource in [
        "Nexus3DPreviewHandler.dll",
        "ffmpeg\\ffmpeg.exe",
        "ffmpeg\\ffprobe.exe",
        "llama-runtime-gpu\\llama-server.exe",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "licenses\\GPL-3.0.txt",
    ] {
        let path = exe_dir.join(resource);
        if !path.is_file() {
            return Err(format!("missing bundled resource: {}", path.display()));
        }
    }

    let library = root.join("library");
    std::fs::create_dir_all(&library).map_err(|e| format!("create sample library: {e}"))?;
    let ffmpeg = exe_dir.join("ffmpeg").join("ffmpeg.exe");
    let ffprobe = exe_dir.join("ffmpeg").join("ffprobe.exe");
    let image = library.join("smoke-image.png");
    let audio = library.join("smoke-audio.wav");

    run_command(
        &ffmpeg,
        [
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=16x16:d=0.1",
            "-frames:v",
            "1",
            "-update",
            "1",
            &image.to_string_lossy(),
        ],
    )?;
    run_command(
        &ffmpeg,
        [
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:duration=0.1",
            &audio.to_string_lossy(),
        ],
    )?;
    run_command(
        &ffprobe,
        [
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            &audio.to_string_lossy(),
        ],
    )?;
    std::fs::write(
        library.join("smoke-model.obj"),
        "o Triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .map_err(|e| format!("write model fixture: {e}"))?;

    let cancel = AtomicBool::new(false);
    let (assets, _) = crate::scanner::scan_single_directory(&library.to_string_lossy(), &cancel);
    let categories: HashSet<_> = assets.iter().map(|asset| asset.category.as_str()).collect();
    for category in ["image", "audio", "3d"] {
        if !categories.contains(category) {
            return Err(format!("scanner did not classify the {category} fixture"));
        }
    }

    let data_dir = crate::paths::app_data_dir();
    crate::database::AssetDatabase::open(&data_dir)
        .map_err(|e| format!("initialize application database: {e}"))?;
    if !data_dir.join("library.db").is_file() {
        return Err("application database was not created".into());
    }
    Ok(())
}

fn run_command<'a>(program: &Path, args: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("launch {}: {e}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{} exited with {}: {}",
        program.display(),
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}
