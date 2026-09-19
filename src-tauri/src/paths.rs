use std::path::{Path, PathBuf};

/// Matches Electron `normalizeAssetPath`: lowercase, forward slashes, trim, collapse slashes, strip trailing slash.
pub fn normalize_asset_path(p: &str) -> String {
    if p.is_empty() {
        return String::new();
    }
    let trimmed = p.trim().replace('\\', "/");
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut last_slash = false;
    for ch in trimmed.chars() {
        if ch == '/' {
            if !last_slash {
                collapsed.push('/');
            }
            last_slash = true;
        } else {
            collapsed.push(ch);
            last_slash = false;
        }
    }
    let lower = collapsed.to_lowercase();
    lower.trim_end_matches('/').to_string()
}

/// FNV-1a 32-bit over UTF-16 code units, matching JS `charCodeAt` + `Math.imul`.
pub fn fast_string_hash(s: &str) -> String {
    let mut hash: u32 = 0x811c9dc5;
    for cu in s.encode_utf16() {
        hash ^= cu as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    format!("{:08x}", hash)
}

pub fn generate_asset_id(file_path: &str) -> String {
    fast_string_hash(&normalize_asset_path(file_path))
}

/// WebView2-compatible URL for a local file.
///
/// Electron could serve `asset:///C:/foo.png` because it registered a privileged
/// custom scheme. Tauri on Windows maps the `asset` protocol to
/// `http://asset.localhost/<encodeURIComponent(path)>` — the webview will not
/// load `asset://` for <img>, <video>, or fetch().
pub fn to_asset_url(file_path: &str) -> String {
    if file_path.is_empty() {
        return String::new();
    }
    if file_path.starts_with("blob:") || file_path.starts_with("data:") {
        return file_path.to_string();
    }
    if file_path.starts_with("http://asset.localhost/")
        || file_path.starts_with("https://asset.localhost/")
        || file_path.starts_with("asset://localhost/")
    {
        return file_path.to_string();
    }
    if file_path.starts_with("asset:") {
        if let Some(p) = asset_url_to_path(file_path) {
            return to_asset_url(&p.to_string_lossy());
        }
        return file_path.to_string();
    }
    if file_path.starts_with("http://") || file_path.starts_with("https://") {
        return file_path.to_string();
    }
    let encoded = encode_uri_component(file_path);
    #[cfg(any(windows, target_os = "android"))]
    {
        format!("http://asset.localhost/{encoded}")
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        format!("asset://localhost/{encoded}")
    }
}

/// encodeURIComponent alphabet (unescaped: A-Z a-z 0-9 - _ . ! ~ * ' ( )).
fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Decode `http://asset.localhost/...`, `asset://localhost/...`, and legacy
/// `asset:///C:/foo` URLs into a filesystem path.
pub fn asset_url_to_path(url: &str) -> Option<PathBuf> {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let rest = strip_asset_prefix(without_query)?;
    decoded_fs_path(rest)
}

fn strip_asset_prefix(url: &str) -> Option<&str> {
    let lower = url.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "http://asset.localhost/",
        "https://asset.localhost/",
        "asset://localhost/",
        "http://asset.localhost",
        "https://asset.localhost",
        "asset://localhost",
    ];
    for prefix in PREFIXES {
        if lower.starts_with(prefix) {
            return Some(url[prefix.len()..].trim_start_matches('/'));
        }
    }
    if lower.starts_with("asset:") {
        return Some(url["asset:".len()..].trim_start_matches('/'));
    }
    None
}

/// Percent-decode a URI path (or encodeURIComponent'd filesystem path) into a PathBuf.
pub fn decoded_fs_path(encoded: &str) -> Option<PathBuf> {
    let trimmed = encoded.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let decoded = percent_decode(trimmed);
    let mut path = decoded;
    let bytes = path.as_bytes();
    if path.len() >= 3
        && (bytes[0] == b'/' || bytes[0] == b'\\')
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        path = path[1..].to_string();
    } else if path.len() >= 2 && path.as_bytes()[0].is_ascii_alphabetic() {
        let sep = path.as_bytes()[1];
        if sep == b'/' || sep == b'\\' {
            path = format!(
                "{}:{}",
                path.as_bytes()[0].to_ascii_uppercase() as char,
                &path[1..]
            );
        }
    }
    if path.is_empty() {
        return None;
    }
    Some(PathBuf::from(
        path.replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Keep Electron's `%APPDATA%/asset-manager` so existing libraries survive the migration.
pub fn app_data_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("NEXUS_APP_DATA") {
        return PathBuf::from(override_dir);
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("asset-manager");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".asset-manager");
    }
    std::env::temp_dir().join("asset-manager")
}

pub fn thumbnail_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("thumbnails")
}

pub fn thumbnail_cache_path(data_dir: &Path, asset_id: &str) -> PathBuf {
    thumbnail_cache_dir(data_dir).join(format!("{asset_id}.webp"))
}

/// Incomplete ffmpeg/Vulkan writes are often 0 bytes after a crash/restart.
/// Treat those as missing so generation resumes instead of marking them ready.
pub const MIN_THUMBNAIL_BYTES: u64 = 32;

pub fn thumbnail_file_usable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(m) => m.is_file() && m.len() >= MIN_THUMBNAIL_BYTES,
        Err(_) => false,
    }
}

/// Staging path for an atomic thumbnail write.
///
/// The suffix must stay a real `.webp` so ffmpeg can infer the muxer.
/// `foo.webp.tmp` is rejected ("Unable to choose an output format").
pub fn thumbnail_tmp_path(dest: &Path) -> PathBuf {
    dest.with_extension("tmp.webp")
}

pub fn commit_thumbnail_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(tmp, dest)
}

pub fn write_thumbnail_file(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = thumbnail_tmp_path(dest);
    std::fs::write(&tmp, bytes)?;
    commit_thumbnail_file(&tmp, dest)
}

pub fn remove_thumbnail_files(dest: &Path) {
    let _ = std::fs::remove_file(dest);
    let _ = std::fs::remove_file(thumbnail_tmp_path(dest));
    // Previous staging name — ffmpeg could not mux this, but leftovers may remain.
    let _ = std::fs::remove_file(dest.with_extension("webp.tmp"));
}

pub fn video_preview_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("video_preview")
}

pub fn image_preview_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("image_preview")
}

pub fn drag_icons_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("drag_icons")
}
