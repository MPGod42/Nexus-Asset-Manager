pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "obj" | "mtl" => "text/plain",
        "stl" => "model/stl",
        "ply" => "application/octet-stream",
        "3mf" => "model/3mf",
        "dae" => "model/vnd.collada+xml",
        "fbx" => "application/octet-stream",
        "usdz" => "model/vnd.usdz+zip",
        "usd" => "model/vnd.usd",
        "blend" => "application/octet-stream",
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" | "pjpeg" | "pjp" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" | "dib" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "tiff" | "tif" => "image/tiff",
        "tga" => "image/x-tga",
        "hdr" => "image/vnd.radiance",
        "exr" => "image/x-exr",
        "psd" => "image/vnd.adobe.photoshop",
        "heic" | "heif" => "image/heic",
        "mp3" => "audio/mpeg",
        "wav" | "wave" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "aiff" | "aif" => "audio/aiff",
        "wma" => "audio/x-ms-wma",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "json" => "application/json",
        "yaml" | "yml" => "text/yaml",
        "xml" => "application/xml",
        "csv" | "tsv" => "text/csv",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "application/javascript",
        "ts" | "tsx" | "jsx" | "py" | "cpp" | "c" | "h" | "hpp" | "cs" | "rs" | "go" | "glsl"
        | "hlsl" | "shader" | "ini" | "env" | "toml" | "log" | "sql" | "bat" | "sh" | "ps1"
        | "diff" | "patch" => "text/plain",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

pub fn is_browser_image_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "apng"
            | "jpg"
            | "jpeg"
            | "jpe"
            | "jfif"
            | "pjpeg"
            | "pjp"
            | "webp"
            | "gif"
            | "svg"
            | "bmp"
            | "dib"
            | "ico"
            | "avif"
    )
}

pub fn is_streaming_text_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt"
            | "md"
            | "json"
            | "yaml"
            | "yml"
            | "xml"
            | "csv"
            | "tsv"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "py"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "rs"
            | "go"
            | "html"
            | "css"
            | "scss"
            | "glsl"
            | "hlsl"
            | "shader"
            | "env"
            | "ini"
            | "toml"
            | "log"
            | "sql"
            | "bat"
            | "sh"
            | "ps1"
            | "diff"
            | "patch"
    )
}

pub fn category_for_ext(ext: &str) -> &'static str {
    let clean = ext.trim_start_matches('.').to_ascii_lowercase();
    match clean.as_str() {
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "3mf" | "dae" | "blend" | "usd"
        | "usdz" => "3d",
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "pjpeg" | "pjp" | "apng" | "webp" | "gif"
        | "svg" | "bmp" | "dib" | "ico" | "avif" | "tiff" | "tif" | "tga" | "hdr" | "exr"
        | "psd" | "heic" | "heif" => "image",
        "pdf" | "txt" | "md" | "json" | "yaml" | "yml" | "xml" | "csv" | "tsv" | "log" | "ini"
        | "toml" | "env" => "document",
        "js" | "ts" | "tsx" | "jsx" | "py" | "cpp" | "c" | "h" | "cs" | "rs" | "go" | "html"
        | "css" | "scss" | "glsl" | "hlsl" | "shader" => "code",
        "mp3" | "wav" | "wave" | "ogg" | "oga" | "opus" | "flac" | "aac" | "m4a" | "aiff"
        | "aif" | "wma" => "audio",
        "mp4" | "webm" | "ogv" | "mov" | "mkv" | "avi" | "wmv" | "m4v" | "flv" => "video",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        "zip" | "rar" | "7z" | "tar" | "gz" => "archive",
        _ => "other",
    }
}

/// Formats the offscreen Vulkan loader can actually mesh (see nexus-vk::load).
/// Other 3d extensions get a procedural icon and must not block the thumbnail queue.
pub fn native_model_thumbnail_supported(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "glb" | "gltf" | "obj" | "stl" | "ply"
    )
}

pub const IGNORED_NAMES: &[&str] = &[
    "node_modules",
    "$recycle.bin",
    "appdata",
    "__pycache__",
    ".cache",
    "dist",
    "dist-electron",
    ".git",
    ".svn",
    ".hg",
    ".idea",
    ".vscode",
    "system volume information",
];

pub fn is_ignored_name(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    IGNORED_NAMES.iter().any(|n| *n == lower)
}
