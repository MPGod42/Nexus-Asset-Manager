use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::catalog::ModelFileSpec;

const HF_UA: &str = "AssetManager/1.0 (Local AI Downloader)";
const SEARCH_INSPECT_LIMIT: usize = 8;
const SEARCH_LIST_LIMIT: usize = 20;
const LARGE_MODEL_BYTES: u64 = 6 * 1024 * 1024 * 1024;
const SKIP_SEARCH_BYTES: u64 = 20 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct HfEntry {
    #[serde(default)]
    pub path: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibleModel {
    pub repo: String,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipeline_tag: Option<String>,
    pub downloads: u64,
    pub likes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quant: Option<String>,
    pub weights: ModelFileSpec,
    pub mmproj: ModelFileSpec,
    pub files: Vec<ModelFileSpec>,
    pub total_size_bytes: u64,
    pub warnings: Vec<String>,
}

pub fn fetch_json(url: &str, timeout_ms: u64) -> Result<serde_json::Value, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent(HF_UA)
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| e.to_string())?;
    let status = res.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(
            "This Hugging Face repo is gated or private. The app can only download public GGUF models."
                .into(),
        );
    }
    if status.as_u16() == 404 {
        return Err("Hugging Face returned 404. Check the repo id (owner/name).".into());
    }
    if !status.is_success() {
        return Err(format!("HTTP {} fetching {url}", status));
    }
    res.json().map_err(|e| e.to_string())
}

/// Accepts `owner/name`, a huggingface.co URL, or a blob/tree URL.
pub fn parse_hf_repo(input: &str) -> Result<String, String> {
    let mut s = input.trim();
    if s.is_empty() {
        return Err(
            "Paste a Hugging Face model URL or owner/name, e.g. Qwen/Qwen3-VL-2B-Instruct-GGUF."
                .into(),
        );
    }
    if let Some(stripped) = s.strip_prefix("https://") {
        s = stripped;
    } else if let Some(stripped) = s.strip_prefix("http://") {
        s = stripped;
    }
    if let Some(stripped) = s.strip_prefix("www.") {
        s = stripped;
    }
    let first = s.split('/').next().unwrap_or("");
    if first.contains('.') && !first.eq_ignore_ascii_case("huggingface.co") {
        return Err("Paste a Hugging Face model URL or owner/name.".into());
    }
    if s.to_ascii_lowercase().starts_with("huggingface.co/") {
        s = &s["huggingface.co/".len()..];
    } else if s.eq_ignore_ascii_case("huggingface.co") {
        return Err("Paste a model path after huggingface.co, e.g. owner/name.".into());
    }
    if let Some(idx) = s.find('?') {
        s = &s[..idx];
    }
    if let Some(idx) = s.find('#') {
        s = &s[..idx];
    }
    s = s.trim_matches('/');
    if s.is_empty() {
        return Err("Paste a Hugging Face model URL or owner/name.".into());
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("datasets/") || lower.starts_with("spaces/") {
        return Err(
            "That link is a dataset or Space. We need a model repo that ships GGUF vision files."
                .into(),
        );
    }
    let mut parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 4
        && (parts[2].eq_ignore_ascii_case("tree")
            || parts[2].eq_ignore_ascii_case("blob")
            || parts[2].eq_ignore_ascii_case("resolve"))
    {
        parts.truncate(2);
    }
    if parts.len() < 2 {
        return Err("Need a Hugging Face repo id in the form owner/name.".into());
    }
    let owner = parts[0];
    let name = parts[1];
    if !is_hf_segment(owner) || !is_hf_segment(name) {
        return Err("Need a Hugging Face repo id in the form owner/name.".into());
    }
    Ok(format!("{owner}/{name}"))
}

fn is_hf_segment(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn encode_repo(repo: &str) -> String {
    repo.split('/')
        .map(|p| urlencoding::encode(p).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn file_spec(path: &str, size: u64) -> ModelFileSpec {
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    ModelFileSpec {
        remote_path: if path != name {
            Some(path.to_string())
        } else {
            None
        },
        name,
        size,
    }
}

pub fn inspect_repo(input: &str) -> Result<CompatibleModel, String> {
    let repo = parse_hf_repo(input)?;
    let meta = fetch_json(
        &format!("https://huggingface.co/api/models/{}", encode_repo(&repo)),
        15000,
    )?;
    if is_gated(&meta) {
        return Err(
            "This Hugging Face repo is gated. The app can only download public GGUF models.".into(),
        );
    }
    if meta
        .get("private")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err("This Hugging Face repo is private.".into());
    }

    let tree_url = format!(
        "https://huggingface.co/api/models/{}/tree/main?recursive=true&limit=1000",
        encode_repo(&repo)
    );
    let tree = fetch_json(&tree_url, 15000)?;
    let entries: Vec<HfEntry> = serde_json::from_value(tree).unwrap_or_default();
    let (weights, mmproj) = pick_vl_files(&entries)?;

    let mut warnings = Vec::new();
    let architecture = meta
        .pointer("/gguf/architecture")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(arch) = &architecture {
        if !is_known_vl_arch(arch) {
            warnings.push(format!(
                "Architecture '{arch}' is untested with this llama.cpp build. It may fail to load."
            ));
        }
    } else {
        warnings.push(
            "Hugging Face did not report a GGUF architecture. The files look like a vision model, but load is not guaranteed.".into(),
        );
    }

    let total = weights.size.saturating_add(mmproj.size);
    if total >= LARGE_MODEL_BYTES {
        warnings.push(format!(
            "This pair is about {:.1} GB and may not fit in typical GPU memory.",
            total as f64 / (1024.0 * 1024.0 * 1024.0)
        ));
    }

    let pipeline_tag = meta
        .get("pipeline_tag")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let name = display_name_from_repo(&repo);
    let description = format!(
        "Hugging Face vision GGUF{}{}",
        architecture
            .as_deref()
            .map(|a| format!(" ({a})"))
            .unwrap_or_default(),
        pipeline_tag
            .as_deref()
            .map(|p| format!(" • {p}"))
            .unwrap_or_default()
    );
    let files = vec![weights.clone(), mmproj.clone()];
    Ok(CompatibleModel {
        repo,
        name,
        description,
        architecture,
        pipeline_tag,
        downloads: meta.get("downloads").and_then(|v| v.as_u64()).unwrap_or(0),
        likes: meta.get("likes").and_then(|v| v.as_u64()).unwrap_or(0),
        quant: quant_label(&weights.name),
        weights,
        mmproj,
        files,
        total_size_bytes: total,
        warnings,
    })
}

pub fn search_compatible_models(query: &str) -> Result<Vec<CompatibleModel>, String> {
    let q = query.trim();
    if let Ok(repo) = parse_hf_repo(q) {
        return Ok(vec![inspect_repo(&repo)?]);
    }

    let list_url = if q.is_empty() {
        format!(
            "https://huggingface.co/api/models?pipeline_tag=image-text-to-text&filter=gguf&sort=downloads&direction=-1&limit={SEARCH_LIST_LIMIT}"
        )
    } else {
        format!(
            "https://huggingface.co/api/models?search={}&filter=gguf&sort=downloads&direction=-1&limit={SEARCH_LIST_LIMIT}",
            urlencoding::encode(q)
        )
    };
    let val = fetch_json(&list_url, 15000)?;
    let items: Vec<serde_json::Value> = serde_json::from_value(val).unwrap_or_default();

    let mut ids: Vec<String> = Vec::new();
    for item in &items {
        let id = item
            .get("id")
            .or_else(|| item.get("modelId"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if id.is_empty() || skip_search_candidate(id, item) {
            continue;
        }
        if !ids.iter().any(|e| e == id) {
            ids.push(id.to_string());
        }
    }
    ids.sort_by_key(|id| if likely_vision_id(id) { 0 } else { 1 });
    ids.truncate(SEARCH_INSPECT_LIMIT);

    let mut found = Vec::new();
    for chunk in ids.chunks(5) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|id| {
                    scope.spawn(|| {
                        inspect_repo(id)
                            .ok()
                            .filter(|m| m.total_size_bytes < SKIP_SEARCH_BYTES)
                    })
                })
                .collect();
            for h in handles {
                if let Ok(Some(m)) = h.join() {
                    found.push(m);
                }
            }
        });
    }

    found.sort_by(|a, b| {
        size_bucket(a.total_size_bytes)
            .cmp(&size_bucket(b.total_size_bytes))
            .then(b.downloads.cmp(&a.downloads))
    });
    Ok(found)
}

fn size_bucket(bytes: u64) -> u8 {
    if bytes > 8 * 1024 * 1024 * 1024 {
        2
    } else if bytes > 4 * 1024 * 1024 * 1024 {
        1
    } else {
        0
    }
}

fn skip_search_candidate(id: &str, item: &serde_json::Value) -> bool {
    let tags = item
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let blob = format!("{id} {tags}").to_ascii_lowercase();
    blob.contains("embedding")
        || blob.contains("rerank")
        || blob.contains("clip-vit")
        || blob.contains("siglip")
}

fn likely_vision_id(id: &str) -> bool {
    let l = id.to_ascii_lowercase();
    [
        "-vl",
        "vl-",
        "llava",
        "moondream",
        "minicpm-v",
        "minicpmv",
        "internvl",
        "pixtral",
        "bakllava",
        "smolvlm",
        "gemma-3",
        "gemma3",
        "qwen2-vl",
        "qwen2.5-vl",
        "qwen3-vl",
        "vision",
    ]
    .iter()
    .any(|n| l.contains(n))
}

fn is_gated(meta: &serde_json::Value) -> bool {
    match meta.get("gated") {
        Some(serde_json::Value::Bool(true)) => true,
        Some(serde_json::Value::String(s)) => {
            let s = s.to_ascii_lowercase();
            s != "false" && !s.is_empty()
        }
        _ => false,
    }
}

fn is_known_vl_arch(arch: &str) -> bool {
    matches!(
        arch.to_ascii_lowercase().as_str(),
        "qwen2vl"
            | "qwen2.5vl"
            | "qwen25vl"
            | "qwen3vl"
            | "llava"
            | "minicpmv"
            | "internvl"
            | "gemma3"
            | "pixtral"
            | "moondream"
            | "phi3v"
            | "smolvlm"
            | "mistral3"
            | "llama"
    )
}

fn display_name_from_repo(repo: &str) -> String {
    repo.rsplit('/')
        .next()
        .unwrap_or(repo)
        .replace("-GGUF", "")
        .replace("-gguf", "")
        .replace('-', " ")
}

pub fn pick_vl_files(entries: &[HfEntry]) -> Result<(ModelFileSpec, ModelFileSpec), String> {
    let mut ggufs: Vec<&HfEntry> = entries
        .iter()
        .filter(|e| {
            let is_file = e
                .kind
                .as_deref()
                .map(|k| k.eq_ignore_ascii_case("file"))
                .unwrap_or(true);
            is_file && e.path.to_ascii_lowercase().ends_with(".gguf")
        })
        .collect();

    if ggufs.is_empty() {
        return Err(
            "No GGUF files in this repo. llama.cpp needs a *-GGUF vision model, not ONNX, safetensors, or PyTorch weights.".into(),
        );
    }

    let mut mmproj_files: Vec<&HfEntry> = ggufs
        .iter()
        .copied()
        .filter(|e| e.path.to_ascii_lowercase().contains("mmproj"))
        .collect();
    ggufs.retain(|e| !e.path.to_ascii_lowercase().contains("mmproj"));

    if mmproj_files.is_empty() {
        return Err(
            "This looks like a text-only GGUF (no mmproj projector). We need a vision-language model that ships both weights and an mmproj file.".into(),
        );
    }
    if ggufs.is_empty() {
        return Err("Found a vision projector (mmproj) but no language-model GGUF weights.".into());
    }

    ggufs.sort_by_key(|e| preference_score(&e.path));
    mmproj_files.sort_by_key(|e| mmproj_score(&e.path));
    let weights_e = ggufs[0];
    let mmproj_e = mmproj_files[0];
    Ok((
        file_spec(&weights_e.path, weights_e.size.unwrap_or(0)),
        file_spec(&mmproj_e.path, mmproj_e.size.unwrap_or(0)),
    ))
}

fn preference_score(path: &str) -> i32 {
    let l = path.to_lowercase();
    if l.contains("q4_k_m") {
        return 10;
    }
    if l.contains("q4_k_s") {
        return 11;
    }
    if l.contains("iq4_xs") {
        return 12;
    }
    if l.contains("q4_0") {
        return 13;
    }
    if l.contains("q4_1") {
        return 14;
    }
    if l.contains("q5_k_m") {
        return 15;
    }
    if l.contains("q5_k_s") {
        return 16;
    }
    if l.contains("q6_k") {
        return 17;
    }
    if l.contains("q8_0") {
        return 18;
    }
    if l.contains("f16") || l.contains("bf16") {
        return 30;
    }
    if l.contains("f32") {
        return 40;
    }
    50
}

fn mmproj_score(path: &str) -> i32 {
    let l = path.to_lowercase();
    if l.contains("f16") {
        return 0;
    }
    if l.contains("bf16") {
        return 1;
    }
    if l.contains("q8_0") {
        return 2;
    }
    5
}

pub fn quant_label(path: &str) -> Option<String> {
    let l = path.to_lowercase();
    const LABELS: [(&str, &str); 16] = [
        ("q4_k_m", "Q4_K_M"),
        ("q4_k_s", "Q4_K_S"),
        ("iq4_xs", "IQ4_XS"),
        ("q5_k_m", "Q5_K_M"),
        ("q5_k_s", "Q5_K_S"),
        ("q6_k", "Q6_K"),
        ("q3_k_m", "Q3_K_M"),
        ("q3_k_s", "Q3_K_S"),
        ("q2_k", "Q2_K"),
        ("q8_0", "Q8_0"),
        ("q4_0", "Q4_0"),
        ("q4_1", "Q4_1"),
        ("bf16", "BF16"),
        ("f16", "F16"),
        ("f32", "F32"),
        ("q5_0", "Q5_0"),
    ];
    for (needle, label) in LABELS {
        if l.contains(needle) {
            return Some(label.into());
        }
    }
    None
}

pub fn download_file(
    url: &str,
    dest: &Path,
    expected: Option<u64>,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    std::fs::create_dir_all(dest.parent().unwrap_or(Path::new("."))).ok();
    let existing = dest.metadata().map(|m| m.len()).unwrap_or(0);
    if let Some(exp) = expected {
        if existing >= exp.saturating_sub(1024) && existing > 0 {
            return Ok(());
        }
    }
    // Do not set a whole-request `timeout`: that 60s cap was aborting GB-sized
    // GGUF downloads. Connect timeout still fails fast on a dead host.
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(8))
        .user_agent(HF_UA)
        .build()
        .map_err(|e| e.to_string())?;

    let mut req = client.get(url);
    if existing > 0 {
        req = req.header("Range", format!("bytes={existing}-"));
    }
    let mut res = req.send().map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    if status == 416 {
        return Ok(());
    }
    let append = status == 206;
    if status != 200 && status != 206 {
        return Err(format!("HTTP {status} downloading {url}"));
    }
    let total = res.content_length().unwrap_or(0) + if append { existing } else { 0 };
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(dest)
        .map_err(|e| e.to_string())?;
    let mut downloaded = if append { existing } else { 0 };
    let mut buf = [0u8; 256 * 1024];
    let mut last_progress = std::time::Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(std::time::Instant::now);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let n = res.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        downloaded += n as u64;
        if last_progress.elapsed() >= Duration::from_millis(200) {
            last_progress = std::time::Instant::now();
            on_progress(downloaded, total.max(downloaded));
        }
    }
    let _ = file.flush();
    on_progress(downloaded, total.max(downloaded));
    Ok(())
}

/// Verify a complete download before it is extracted or executed.
pub fn verify_sha256_file(path: &Path, expected: &str) -> Result<(), String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ))
    }
}

pub fn hf_resolve_url(repo: &str, filename: &str) -> String {
    let repo_enc = encode_repo(repo);
    let file_enc = filename
        .split('/')
        .map(|p| urlencoding::encode(p).into_owned())
        .collect::<Vec<_>>()
        .join("/");
    format!("https://huggingface.co/{repo_enc}/resolve/main/{file_enc}")
}

pub fn remote_file_path(file: &ModelFileSpec) -> &str {
    file.remote_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .unwrap_or(&file.name)
}
