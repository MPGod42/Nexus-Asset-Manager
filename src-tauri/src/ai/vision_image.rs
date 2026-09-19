use std::ops::Deref;
use std::path::{Path, PathBuf};

use base64::Engine;

const MAX_EDGE: u32 = 384;

/// Turn a data URL, asset:// URL, or filesystem path into a PNG/JPEG data URL
/// llama.cpp's stb_image loader can actually decode. Runs on the AI worker thread
/// so the webview never does Image/Canvas conversion or ships megabytes of base64.
pub fn prepare_vision_data_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = load_bytes(trimmed)?;
    if bytes.len() < 24 {
        return None;
    }
    bytes_to_compatible_data_url(&bytes)
}

fn load_bytes(input: &str) -> Option<Vec<u8>> {
    if input.starts_with("data:") {
        return decode_data_url(input);
    }
    let path = resolve_fs_path(input)?;
    if !path.is_file() {
        return None;
    }
    if is_non_image_ext(&path) {
        return None;
    }
    std::fs::read(&path).ok()
}

fn resolve_fs_path(input: &str) -> Option<PathBuf> {
    if let Some(p) = crate::paths::asset_url_to_path(input) {
        return Some(p);
    }
    let p = PathBuf::from(input);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

fn is_non_image_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "glb"
            | "gltf"
            | "obj"
            | "fbx"
            | "stl"
            | "3mf"
            | "ply"
            | "dae"
            | "blend"
            | "mp4"
            | "webm"
            | "mov"
            | "mkv"
            | "avi"
            | "wav"
            | "mp3"
            | "ogg"
            | "flac"
            | "pdf"
            | "zip"
            | "7z"
            | "rar"
    )
}

fn decode_data_url(input: &str) -> Option<Vec<u8>> {
    let comma = input.find(',')?;
    let meta = &input[..comma];
    let payload = input[comma + 1..].trim();
    if meta.contains(";base64") {
        base64::engine::general_purpose::STANDARD
            .decode(payload)
            .ok()
    } else {
        Some(payload.as_bytes().to_vec())
    }
}

pub(crate) fn bytes_to_compatible_data_url(bytes: &[u8]) -> Option<String> {
    if is_jpeg(bytes) {
        return Some(wrap("image/jpeg", bytes));
    }
    if is_png(bytes) {
        return Some(wrap("image/png", bytes));
    }
    if is_webp(bytes) {
        let decoded = webp::Decoder::new(bytes).decode()?;
        let w = decoded.width();
        let h = decoded.height();
        let bpp = if decoded.layout().is_alpha() { 4 } else { 3 };
        let (pixels, w, h) = downscale_pixels(decoded.deref(), w, h, bpp, MAX_EDGE);
        let png = encode_png(&pixels, w, h, bpp == 4)?;
        return Some(wrap("image/png", &png));
    }
    None
}

fn wrap(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10]
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

fn encode_png(pixels: &[u8], width: u32, height: u32, has_alpha: bool) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(if has_alpha {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
    }
    Some(buf)
}

fn downscale_pixels(
    pixels: &[u8],
    width: u32,
    height: u32,
    bpp: usize,
    max_edge: u32,
) -> (Vec<u8>, u32, u32) {
    let edge = width.max(height);
    if edge <= max_edge || width == 0 || height == 0 || bpp == 0 {
        return (pixels.to_vec(), width, height);
    }
    let nw = ((width as f32) * (max_edge as f32 / edge as f32))
        .round()
        .max(1.0) as u32;
    let nh = ((height as f32) * (max_edge as f32 / edge as f32))
        .round()
        .max(1.0) as u32;
    let mut out = vec![0u8; nw as usize * nh as usize * bpp];
    for y in 0..nh {
        let sy = (y * height / nh).min(height - 1);
        for x in 0..nw {
            let sx = (x * width / nw).min(width - 1);
            let si = (sy as usize * width as usize + sx as usize) * bpp;
            let di = (y as usize * nw as usize + x as usize) * bpp;
            out[di..di + bpp].copy_from_slice(&pixels[si..si + bpp]);
        }
    }
    (out, nw, nh)
}

pub fn collect_image_inputs(payload: &serde_json::Value, user_data: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.iter().any(|e| e == &s) {
            out.push(s);
        }
    };
    if let Some(arr) = payload.get("imagePaths").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(s) = v.as_str() {
                push(s.to_string());
            }
        }
    }
    if let Some(arr) = payload.get("images").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(s) = v.as_str() {
                push(s.to_string());
            }
        }
    }
    if let Some(id) = payload.get("assetId").and_then(|v| v.as_str()) {
        if !id.is_empty() {
            let cache = crate::paths::thumbnail_cache_path(user_data, id);
            if cache.is_file() {
                push(cache.to_string_lossy().into_owned());
            }
        }
    }
    if let Some(path) = payload.pointer("/assetInfo/path").and_then(|v| v.as_str()) {
        push(path.to_string());
    }
    out
}
