use std::path::Path;
use std::process::Stdio;
use std::sync::OnceLock;

use crate::hasher::compute_fast_file_hash;
use crate::jobs;
use crate::mime::is_browser_image_ext;
use crate::paths::{
    commit_thumbnail_file, fast_string_hash, image_preview_dir, normalize_asset_path,
    thumbnail_cache_path, thumbnail_file_usable, thumbnail_tmp_path, to_asset_url,
    video_preview_dir, write_thumbnail_file,
};

/// Strict LRU cache ceilings for transcoded preview files in `%APPDATA%`.
const MAX_VIDEO_PREVIEW_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_IMAGE_PREVIEW_CACHE_BYTES: u64 = 256 * 1024 * 1024;
/// Above this source size, fallback video re-encodes are capped to a lightweight
/// 90-second 720p preview so multi-GB unsupported movies cannot freeze FFmpeg
/// for minutes or dump gigabytes into the cache folder.
const LARGE_VIDEO_REENCODE_THRESHOLD_BYTES: u64 = 150 * 1024 * 1024;
/// Skip fast remux copy when the source file itself exceeds this size (avoid
/// duplicating multi-GB movies on disk just for container remux).
const MAX_REMUX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;

static FFMPEG_OK: OnceLock<bool> = OnceLock::new();

pub fn ffmpeg_available() -> bool {
    *FFMPEG_OK.get_or_init(|| {
        jobs::media_command("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

pub fn media_duration(path: &Path) -> Option<f64> {
    let out = jobs::run_tool(
        "ffprobe",
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            &path.to_string_lossy(),
        ],
    )?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

pub fn probe_image_size(path: &Path) -> Option<(u32, u32)> {
    let out = jobs::run_tool(
        "ffprobe",
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
            &path.to_string_lossy(),
        ],
    )?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (w, h) = text.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn run_ffmpeg(args: &[&str]) -> bool {
    jobs::run_ffmpeg(args)
}

#[derive(Clone, Debug)]
pub struct GeneratedThumb {
    pub url: String,
    pub duration: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

pub fn generate_video_thumbnail(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    jobs::with_ffmpeg(|| generate_video_thumbnail_inner(data_dir, asset_id, file_path))
}

fn generate_video_thumbnail_inner(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    if !ffmpeg_available() || !file_path.exists() {
        return None;
    }
    let out = thumbnail_cache_path(data_dir, asset_id);
    std::fs::create_dir_all(out.parent()?).ok()?;
    ffmpeg_video_thumbnail(&out, file_path)
}

fn ffmpeg_video_thumbnail(out: &Path, file_path: &Path) -> Option<GeneratedThumb> {
    let tmp = thumbnail_tmp_path(out);
    let mut seek = 1.5f64;
    let duration = media_duration(file_path);
    if let Some(dur) = duration {
        if dur > 0.5 {
            let ratio = 0.28 + fastrand() * 0.12;
            seek = (dur * ratio).clamp(0.1, (dur - 0.2).max(0.1));
        }
    }
    let input = file_path.to_string_lossy().to_string();
    let output = tmp.to_string_lossy().to_string();
    let vf = "scale=280:280:force_original_aspect_ratio=decrease,pad=280:280:(ow-iw)/2:(oh-ih)/2:color=0x0f172a";
    let ok = run_ffmpeg(&[
        "-y",
        "-ss",
        &format!("{seek:.3}"),
        "-i",
        &input,
        "-vf",
        vf,
        "-vframes",
        "1",
        "-c:v",
        "libwebp",
        "-f",
        "webp",
        "-quality",
        "85",
        &output,
    ]);
    if !ok || !thumbnail_file_usable(&tmp) {
        let ok2 = run_ffmpeg(&[
            "-y",
            "-ss",
            "00:00:00.1",
            "-i",
            &input,
            "-vf",
            vf,
            "-vframes",
            "1",
            "-c:v",
            "libwebp",
            "-f",
            "webp",
            "-quality",
            "85",
            &output,
        ]);
        if !ok2 || !thumbnail_file_usable(&tmp) {
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
    }
    commit_thumbnail_file(&tmp, out).ok()?;
    Some(GeneratedThumb {
        url: format!("{}?t={}", to_asset_url(&out.to_string_lossy()), now_ms()),
        duration,
        width: None,
        height: None,
    })
}

pub fn generate_image_thumbnail(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    jobs::with_ffmpeg(|| generate_image_thumbnail_inner(data_dir, asset_id, file_path))
}

fn generate_image_thumbnail_inner(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    if !ffmpeg_available() || !file_path.exists() {
        return None;
    }
    let out = thumbnail_cache_path(data_dir, asset_id);
    std::fs::create_dir_all(out.parent()?).ok()?;
    let tmp = thumbnail_tmp_path(&out);
    let input = file_path.to_string_lossy().to_string();
    let output = tmp.to_string_lossy().to_string();
    let vf = "scale=280:280:force_original_aspect_ratio=decrease,pad=280:280:(ow-iw)/2:(oh-ih)/2:color=0x0f172a";
    if !run_ffmpeg(&[
        "-y", "-i", &input, "-vf", vf, "-vframes", "1", "-c:v", "libwebp", "-f", "webp", "-quality", "85",
        &output,
    ]) || !thumbnail_file_usable(&tmp)
    {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    commit_thumbnail_file(&tmp, &out).ok()?;
    let size = probe_image_size(file_path);
    Some(GeneratedThumb {
        url: format!("{}?t={}", to_asset_url(&out.to_string_lossy()), now_ms()),
        duration: None,
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
    })
}

pub fn generate_audio_thumbnail(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    jobs::with_ffmpeg(|| generate_audio_thumbnail_inner(data_dir, asset_id, file_path))
}

fn generate_audio_thumbnail_inner(
    data_dir: &Path,
    asset_id: &str,
    file_path: &Path,
) -> Option<GeneratedThumb> {
    if !ffmpeg_available() || !file_path.exists() {
        return None;
    }
    let out = thumbnail_cache_path(data_dir, asset_id);
    std::fs::create_dir_all(out.parent()?).ok()?;
    let tmp = thumbnail_tmp_path(&out);
    let input = file_path.to_string_lossy().to_string();
    let output = tmp.to_string_lossy().to_string();
    let filter = "[0:a]aformat=channel_layouts=mono,showwavespic=s=250x160:colors=0x38bdf8|0x6366f1[wave];color=c=0x090d16:s=280x280[bg];[bg][wave]overlay=(W-w)/2:(H-h)/2[out]";
    if !run_ffmpeg(&[
        "-y",
        "-i",
        &input,
        "-filter_complex",
        filter,
        "-map",
        "[out]",
        "-vframes",
        "1",
        "-c:v",
        "libwebp",
        "-f",
        "webp",
        "-quality",
        "85",
        &output,
    ]) || !thumbnail_file_usable(&tmp)
    {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    commit_thumbnail_file(&tmp, &out).ok()?;
    Some(GeneratedThumb {
        url: format!("{}?t={}", to_asset_url(&out.to_string_lossy()), now_ms()),
        duration: media_duration(file_path),
        width: None,
        height: None,
    })
}

/// Convert non-browser image formats (PSD/TGA/EXR/HDR/TIFF/HEIC) to a cached WebP
/// so the inspector can display them. Browser-native formats are served directly.
pub fn get_preview_image_url(data_dir: &Path, file_path: &Path) -> String {
    let normalized = file_path.to_string_lossy().to_string();
    if !file_path.exists() {
        return to_asset_url(&normalized);
    }
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_browser_image_ext(&ext) {
        return to_asset_url(&normalized);
    }
    if !ffmpeg_available() {
        return to_asset_url(&normalized);
    }
    let preview_dir = image_preview_dir(data_dir);
    let _ = std::fs::create_dir_all(&preview_dir);
    let key = fast_string_hash(&normalize_asset_path(&normalized));
    let cached = preview_dir.join(format!("{key}.webp"));
    if let (Ok(src), Ok(dst)) = (std::fs::metadata(file_path), std::fs::metadata(&cached)) {
        if dst.len() > 0 && mtime(&dst) >= mtime(&src) {
            return to_asset_url(&cached.to_string_lossy());
        }
    }
    jobs::with_ffmpeg(|| {
        prune_dir_lru(&preview_dir, MAX_IMAGE_PREVIEW_CACHE_BYTES);
        let input = file_path.to_string_lossy().to_string();
        let tmp = preview_dir.join(format!("{key}.tmp.webp"));
        let output = tmp.to_string_lossy().to_string();
        let vf = "scale='min(2048,iw)':'min(2048,ih)':force_original_aspect_ratio=decrease";
        let ok = run_ffmpeg(&[
            "-y",
            "-i",
            &input,
            "-vf",
            vf,
            "-frames:v",
            "1",
            "-c:v",
            "libwebp",
            "-quality",
            "90",
            &output,
        ]);
        if ok && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
            let _ = std::fs::remove_file(&cached);
            if std::fs::rename(&tmp, &cached).is_ok() {
                prune_dir_lru(&preview_dir, MAX_IMAGE_PREVIEW_CACHE_BYTES);
                return to_asset_url(&cached.to_string_lossy());
            }
        }
        let _ = std::fs::remove_file(&tmp);
        to_asset_url(&normalized)
    })
}

pub fn get_playable_url(data_dir: &Path, file_path: &Path, force_transcode: bool) -> String {
    let normalized = file_path.to_string_lossy().to_string();
    if !file_path.exists() {
        return to_asset_url(&normalized);
    }
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // Chromium/Edge plays mp4, webm, ogv, m4v, mov, and mkv (H.264/HEVC/VP9/AV1)
    // directly with HTTP Range streaming. Only fall back to FFmpeg when forced
    // after a decode error or for legacy containers (avi/wmv/flv).
    if !force_transcode && matches!(ext.as_str(), "mp4" | "webm" | "ogv" | "m4v" | "mov" | "mkv") {
        return to_asset_url(&normalized);
    }
    if !ffmpeg_available() {
        return to_asset_url(&normalized);
    }
    let preview_dir = video_preview_dir(data_dir);
    let _ = std::fs::create_dir_all(&preview_dir);
    let key = fast_string_hash(&format!(
        "{}{}",
        normalize_asset_path(&normalized),
        if force_transcode { "_tc" } else { "" }
    ));
    let cached = preview_dir.join(format!("{key}.mp4"));
    let src_meta = std::fs::metadata(file_path).ok();
    if let (Some(src), Ok(dst)) = (src_meta.as_ref(), std::fs::metadata(&cached)) {
        if dst.len() > 0 && mtime(&dst) >= mtime(src) {
            return to_asset_url(&cached.to_string_lossy());
        }
    }
    let src_len = src_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    jobs::with_ffmpeg(|| {
        prune_dir_lru(&preview_dir, MAX_VIDEO_PREVIEW_CACHE_BYTES);
        let url = transcode_playable(&normalized, &cached, force_transcode, src_len);
        prune_dir_lru(&preview_dir, MAX_VIDEO_PREVIEW_CACHE_BYTES);
        url
    })
}

fn transcode_playable(
    normalized: &str,
    cached: &Path,
    force_transcode: bool,
    src_len: u64,
) -> String {
    let tmp = cached.with_extension("tmp.mp4");
    let out = tmp.to_string_lossy().to_string();
    if !force_transcode && src_len <= MAX_REMUX_SOURCE_BYTES {
        let ok = run_ffmpeg(&[
            "-y",
            "-i",
            normalized,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "192k",
            "-sn",
            "-movflags",
            "+faststart",
            &out,
        ]);
        if ok && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
            let _ = std::fs::remove_file(cached);
            if std::fs::rename(&tmp, cached).is_ok() {
                return to_asset_url(&cached.to_string_lossy());
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }

    let ok = if src_len > LARGE_VIDEO_REENCODE_THRESHOLD_BYTES {
        // Cap large unsupported movies to a fast 90s 720p preview clip so we
        // never lock FFmpeg for 20 minutes or write multi-GB temp files.
        run_ffmpeg(&[
            "-y",
            "-t",
            "90",
            "-i",
            normalized,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-vf",
            "scale='min(1280,iw)':'min(720,ih)':force_original_aspect_ratio=decrease,scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "25",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "128k",
            "-sn",
            "-movflags",
            "+faststart",
            &out,
        ])
    } else {
        run_ffmpeg(&[
            "-y",
            "-i",
            normalized,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "23",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "128k",
            "-sn",
            "-movflags",
            "+faststart",
            &out,
        ])
    };
    if ok && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = std::fs::remove_file(cached);
        if std::fs::rename(&tmp, cached).is_ok() {
            return to_asset_url(&cached.to_string_lossy());
        }
    }
    let _ = std::fs::remove_file(&tmp);
    to_asset_url(normalized)
}

fn prune_dir_lru(dir: &Path, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((path, len, modified));
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

pub fn save_thumbnail_data(data_dir: &Path, asset_id: &str, base64_data: &str) -> Option<String> {
    if base64_data.starts_with("asset://") || base64_data.starts_with("http") {
        return Some(base64_data.to_string());
    }
    if !base64_data.starts_with("data:image") {
        return None;
    }
    let clean = base64_data.split(',').nth(1).unwrap_or("");
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean)
        .ok()?;
    let path = thumbnail_cache_path(data_dir, asset_id);
    write_thumbnail_file(&path, &bytes).ok()?;
    Some(to_asset_url(&path.to_string_lossy()))
}

pub fn hash_for_asset(path: &Path, size: i64) -> String {
    compute_fast_file_hash(path, if size > 0 { Some(size as u64) } else { None })
}

fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn fastrand() -> f64 {
    let t = now_ms() as u64;
    ((t.wrapping_mul(6364136223846793005) >> 33) as f64) / (u32::MAX as f64)
}
