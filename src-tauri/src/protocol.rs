use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use tauri::http::{header, Method, Request, Response, StatusCode};

use crate::mime::{is_streaming_text_ext, mime_for_ext};
use crate::paths::asset_url_to_path;

/// WebView2's `SHCreateMemStream` takes a `u32` size and panics on overflow.
const MAX_WEBVIEW_BODY: u64 = (u32::MAX as u64) - 1;
/// Range responses are capped so a `bytes=0-` on a multi-GB video cannot
/// allocate huge buffers or stall seeks. 4 MiB keeps seeking snappy.
const MAX_RANGE_BODY: u64 = 4 * 1024 * 1024;
/// Full GET without Range — models/images that fit in memory, still below u32.
const MAX_FULL_GET_BODY: u64 = 512 * 1024 * 1024;

pub fn handle_asset_request(request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() == Method::OPTIONS {
        return cors_preflight();
    }

    let uri = request.uri();
    let url = uri.to_string();
    let path = match path_from_uri(uri).or_else(|| asset_url_to_path(&url)) {
        Some(p) => p,
        None => return text_response(StatusCode::BAD_REQUEST, "Invalid asset URL"),
    };

    if !path.exists() {
        return text_response(
            StatusCode::NOT_FOUND,
            &format!("File Not Found: {}", path.display()),
        );
    }

    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return text_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if meta.is_dir() {
        return text_response(StatusCode::BAD_REQUEST, "Directory requested");
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let content_type = content_type_for(&ext);
    let file_size = meta.len();

    if request.method() == Method::HEAD {
        return empty_with_headers(
            StatusCode::OK,
            &content_type,
            file_size,
            "bytes",
            cache_control(&url, &ext, file_size),
        );
    }

    let range_header = request
        .headers()
        .get("Range")
        .or_else(|| request.headers().get("range"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if let Some(range) = range_header {
        if file_size > 0 {
            return serve_range(&path, &content_type, file_size, &range);
        }
    }

    let cache = cache_control(&url, &ext, file_size);

    match read_file_capped(&path, file_size) {
        Ok(bytes) => with_cors(
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, content_type)
                .header(header::CONTENT_LENGTH, bytes.len().to_string())
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CACHE_CONTROL, cache),
            bytes,
        ),
        Err(e) => text_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Asset load error: {e}"),
        ),
    }
}

fn path_from_uri(uri: &tauri::http::Uri) -> Option<std::path::PathBuf> {
    let raw = uri.path();
    if raw.is_empty() || raw == "/" {
        return None;
    }
    let trimmed = raw.trim_start_matches('/');
    crate::paths::decoded_fs_path(trimmed)
}

fn cache_control(url: &str, ext: &str, file_size: u64) -> &'static str {
    let stream_text = url.contains("stream=1") || is_streaming_text_ext(ext);
    if stream_text || file_size > 64 * 1024 * 1024 {
        "no-cache"
    } else {
        "public, max-age=86400"
    }
}

fn content_type_for(ext: &str) -> String {
    let mime = mime_for_ext(ext);
    if mime.starts_with("text/")
        || mime == "application/json"
        || mime == "application/javascript"
        || mime == "application/xml"
        || mime == "application/csv"
        || mime == "text/csv"
        || mime == "text/markdown"
        || mime == "text/yaml"
    {
        if mime.contains("charset") {
            mime.to_string()
        } else {
            format!("{mime}; charset=utf-8")
        }
    } else {
        mime.to_string()
    }
}

fn serve_range(
    path: &std::path::Path,
    content_type: &str,
    file_size: u64,
    range: &str,
) -> Response<Vec<u8>> {
    let spec = range
        .trim()
        .strip_prefix("bytes=")
        .unwrap_or(range)
        .split(',')
        .next()
        .unwrap_or("")
        .trim();
    let mut parts = spec.splitn(2, '-');
    let start_str = parts.next().unwrap_or("").trim();
    let end_str = parts.next().unwrap_or("").trim();

    let (start, requested_end) = if start_str.is_empty() {
        // Suffix range `bytes=-N`: last N bytes (used by MP4/MOV players to read
        // trailing `moov` atoms without buffering the whole file).
        let suffix: u64 = end_str.parse().unwrap_or(0);
        if suffix == 0 {
            return with_cors(
                Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                    .header(header::ACCEPT_RANGES, "bytes"),
                Vec::new(),
            );
        }
        let s = file_size.saturating_sub(suffix);
        (s, file_size.saturating_sub(1))
    } else {
        let s: u64 = start_str.parse().unwrap_or(0);
        let e: u64 = if !end_str.is_empty() {
            end_str.parse().unwrap_or(file_size.saturating_sub(1))
        } else {
            file_size.saturating_sub(1)
        };
        (s, e)
    };

    let Some((start, end)) = clamp_byte_range(file_size, start, requested_end) else {
        return with_cors(
            Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                .header(header::ACCEPT_RANGES, "bytes"),
            Vec::new(),
        );
    };

    let len = (end - start + 1) as usize;
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return text_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if file.seek(SeekFrom::Start(start)).is_err() {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
    }
    let mut buf = vec![0u8; len];
    if file.read_exact(&mut buf).is_err() {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "read failed");
    }

    with_cors(
        Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, content_type)
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{file_size}"),
            )
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, "no-cache"),
        buf,
    )
}

/// Inclusive byte range that fits in one WebView2 memory-stream response.
fn clamp_byte_range(file_size: u64, start: u64, requested_end: u64) -> Option<(u64, u64)> {
    if file_size == 0 || start >= file_size {
        return None;
    }
    let file_end = file_size - 1;
    let mut end = requested_end.min(file_end);
    if start > end {
        return None;
    }
    let max_end = start.saturating_add(MAX_RANGE_BODY - 1).min(file_end);
    if end > max_end {
        end = max_end;
    }
    let len = end - start + 1;
    if len == 0 || len > MAX_WEBVIEW_BODY {
        return None;
    }
    Some((start, end))
}

fn read_file_capped(path: &std::path::Path, size: u64) -> std::io::Result<Vec<u8>> {
    if size > MAX_FULL_GET_BODY.min(MAX_WEBVIEW_BODY) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "file too large to buffer without a Range request",
        ));
    }
    std::fs::read(path)
}

fn cors_preflight() -> Response<Vec<u8>> {
    with_cors(
        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_MAX_AGE, "86400"),
        Vec::new(),
    )
}

fn empty_with_headers(
    status: StatusCode,
    content_type: &str,
    file_size: u64,
    accept_ranges: &str,
    cache: &str,
) -> Response<Vec<u8>> {
    with_cors(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CONTENT_LENGTH, file_size.to_string())
            .header(header::ACCEPT_RANGES, accept_ranges)
            .header(header::CACHE_CONTROL, cache),
        Vec::new(),
    )
}

fn apply_cors(builder: tauri::http::response::Builder) -> tauri::http::response::Builder {
    builder
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
        .header(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            "Range, Content-Type, Accept",
        )
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Content-Length, Content-Range, Accept-Ranges, Content-Type",
        )
}

fn with_cors(builder: tauri::http::response::Builder, body: Vec<u8>) -> Response<Vec<u8>> {
    apply_cors(builder).body(body).unwrap_or_else(|_| {
        text_response(StatusCode::INTERNAL_SERVER_ERROR, "response build failed")
    })
}

fn text_response(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    apply_cors(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8"),
    )
    .body(msg.as_bytes().to_vec())
    .unwrap_or_else(|_| Response::new(msg.as_bytes().to_vec()))
}
