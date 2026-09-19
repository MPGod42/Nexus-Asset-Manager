use super::catalog::{
    builtin_models, removed_model_ids, resolve_model_id, ModelInfo, DEFAULT_MODEL_ID,
};
use super::downloader::{download_file, hf_resolve_url, inspect_repo, remote_file_path};
use super::llama_server::LlamaServerManager;
use super::stats::{has_vulkan_loader, StatsMonitor};
use super::vision_image::{
    bytes_to_compatible_data_url, collect_image_inputs, prepare_vision_data_url,
};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

struct InferJob {
    ai: Arc<AIManager>,
    payload: Value,
    reply: tokio::sync::oneshot::Sender<Value>,
}

fn infer_tx() -> mpsc::Sender<InferJob> {
    static SLOT: Mutex<Option<mpsc::Sender<InferJob>>> = Mutex::new(None);
    let mut slot = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = slot.as_ref() {
        return tx.clone();
    }
    let (tx, rx) = mpsc::channel::<InferJob>();
    match std::thread::Builder::new()
        .name("ai-infer".into())
        .spawn(move || {
            crate::jobs::lower_current_thread_priority();
            while let Ok(job) = rx.recv() {
                let result = job.ai.infer_vision(job.payload);
                let _ = job.reply.send(result);
            }
        }) {
        Ok(_) => {
            *slot = Some(tx.clone());
            tx
        }
        Err(_) => tx,
    }
}

/// Run vision inference on the dedicated AI thread. The async command parks on
/// a oneshot so the Tauri blocking pool stays free for library/thumbnail IPC.
pub async fn infer_async(ai: Arc<AIManager>, payload: Value) -> Value {
    let (reply, rx) = tokio::sync::oneshot::channel();
    if infer_tx().send(InferJob { ai, payload, reply }).is_err() {
        return json!({
            "suggestions": [],
            "model": "",
            "error": "AI worker unavailable"
        });
    }
    rx.await.unwrap_or_else(|_| {
        json!({
            "suggestions": [],
            "model": "",
            "error": "AI worker dropped"
        })
    })
}

pub struct AIManager {
    user_data: PathBuf,
    current_id: Mutex<String>,
    custom: Mutex<Vec<ModelInfo>>,
    cancel: Arc<AtomicBool>,
    downloading: AtomicBool,
    server: LlamaServerManager,
    stats: Mutex<StatsMonitor>,
    loaded: AtomicBool,
    infer_lock: Mutex<()>,
    abort: Mutex<bool>,
}

impl AIManager {
    pub fn set_resource_dir(&self, dir: PathBuf) {
        self.server.set_resource_dir(dir);
    }

    pub fn new(user_data: PathBuf, resource_dir: PathBuf) -> Self {
        prune_removed(&user_data);
        let custom = load_custom(&user_data);
        Self {
            user_data: user_data.clone(),
            current_id: Mutex::new(DEFAULT_MODEL_ID.into()),
            custom: Mutex::new(custom),
            cancel: Arc::new(AtomicBool::new(false)),
            downloading: AtomicBool::new(false),
            server: LlamaServerManager::new(user_data, resource_dir),
            stats: Mutex::new(StatsMonitor::new()),
            loaded: AtomicBool::new(false),
            infer_lock: Mutex::new(()),
            abort: Mutex::new(false),
        }
    }

    pub fn models_dir(&self, model_id: Option<&str>) -> PathBuf {
        let id = resolve_model_id(model_id.unwrap_or(&self.current_id.lock().unwrap()));
        self.user_data.join("models").join(id)
    }

    pub fn get_available_models(&self) -> Vec<ModelInfo> {
        let mut out: Vec<ModelInfo> = builtin_models().into_values().collect();
        out.extend(self.custom.lock().unwrap().clone());
        out
    }

    pub fn set_model(&self, model_id: &str) -> ModelInfo {
        let id = resolve_model_id(model_id);
        *self.current_id.lock().unwrap() = id.clone();
        self.lookup(&id)
            .unwrap_or_else(|| builtin_models().remove(DEFAULT_MODEL_ID).unwrap())
    }

    fn lookup(&self, id: &str) -> Option<ModelInfo> {
        if let Some(m) = builtin_models().get(id) {
            return Some(m.clone());
        }
        self.custom
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.id == id)
            .cloned()
    }

    pub fn get_model_status(&self, model_id: Option<&str>) -> Value {
        let id = resolve_model_id(model_id.unwrap_or(&self.current_id.lock().unwrap()));
        let info = self.lookup(&id);
        let name = info
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_else(|| id.clone());
        let dir = self.user_data.join("models").join(&id);
        if !dir.exists() {
            return json!({
                "status": "not_downloaded",
                "downloadedBytes": 0,
                "totalBytes": info.as_ref().map(|m| m.total_size_bytes).unwrap_or(0),
                "diskSize": 0,
                "diskSizeFormatted": "0 B",
                "modelId": id,
                "modelName": name,
                "missingFiles": info.as_ref().map(|m| m.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()).unwrap_or_default()
            });
        }
        let mut missing = Vec::new();
        let mut downloaded = 0u64;
        if let Some(info) = &info {
            for f in &info.files {
                let p = dir.join(&f.name);
                match p.metadata() {
                    Ok(m) => {
                        downloaded += m.len();
                        if f.size > 10 * 1024 * 1024 && m.len() + 1024 * 1024 < f.size {
                            missing.push(f.name.clone());
                        } else if m.len() < 100 * 1024 {
                            missing.push(f.name.clone());
                        }
                    }
                    Err(_) => missing.push(f.name.clone()),
                }
            }
        }
        let disk = dir_size(&dir);
        let status = if missing.is_empty() && disk > 50 * 1024 * 1024 {
            "downloaded"
        } else if missing.is_empty() {
            "not_downloaded"
        } else {
            "corrupted"
        };
        json!({
            "status": status,
            "downloadedBytes": downloaded,
            "totalBytes": info.as_ref().map(|m| m.total_size_bytes).unwrap_or(downloaded),
            "diskSize": disk,
            "diskSizeFormatted": format_bytes(disk),
            "modelId": id,
            "modelName": name,
            "missingFiles": missing
        })
    }

    pub fn download_or_repair(&self, app: Option<&AppHandle>, model_id: Option<&str>) -> Value {
        if self.downloading.swap(true, Ordering::SeqCst) {
            return json!({ "success": false, "error": "Download already in progress" });
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.download_or_repair_inner(app, model_id)
        }));
        self.downloading.store(false, Ordering::SeqCst);
        match result {
            Ok(v) => v,
            Err(_) => {
                emit_download(
                    app,
                    json!({
                        "status": "error",
                        "percent": 0,
                        "error": "The download thread crashed. Try again."
                    }),
                );
                json!({ "success": false, "error": "download panicked" })
            }
        }
    }

    fn download_or_repair_inner(&self, app: Option<&AppHandle>, model_id: Option<&str>) -> Value {
        self.cancel.store(false, Ordering::Relaxed);
        let id = resolve_model_id(model_id.unwrap_or(&self.current_id.lock().unwrap()));
        let info = match self.lookup(&id) {
            Some(m) => m,
            None => {
                emit_download(
                    app,
                    json!({
                        "status": "error",
                        "error": "Unknown model",
                    }),
                );
                return json!({ "success": false, "error": "Unknown model" });
            }
        };
        let dir = self.user_data.join("models").join(&id);
        let _ = std::fs::create_dir_all(&dir);
        let total: u64 = info.files.iter().map(|f| f.size).sum();
        let total_files = info.files.len();
        let mut downloaded_total = 0u64;
        let start = std::time::Instant::now();
        for (index, file) in info.files.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                emit_download(app, json!({ "status": "cancelled", "percent": 0 }));
                return json!({ "success": false, "error": "cancelled" });
            }
            let dest = dir.join(&file.name);
            let url = hf_resolve_url(&info.repo, remote_file_path(file));
            let cancel = self.cancel.clone();
            let app2 = app.cloned();
            let fname = file.name.clone();
            let file_index = index + 1;
            let res = download_file(&url, &dest, Some(file.size), &cancel, |d, _t| {
                let elapsed = start.elapsed().as_secs_f64().max(0.001);
                let speed = (downloaded_total + d) as f64 / elapsed / (1024.0 * 1024.0);
                let percent = if total > 0 {
                    ((downloaded_total + d) as f64 / total as f64) * 100.0
                } else {
                    0.0
                };
                emit_download(
                    app2.as_ref(),
                    json!({
                        "status": "downloading",
                        "percent": percent,
                        "downloadedBytes": downloaded_total + d,
                        "totalBytes": total,
                        "speedMBps": speed,
                        "currentFile": fname,
                        "fileIndex": file_index,
                        "totalFiles": total_files
                    }),
                );
            });
            if let Err(e) = res {
                self.append_error(&format!("Download failed: {e}"));
                let status = if e == "cancelled" {
                    "cancelled"
                } else {
                    "error"
                };
                emit_download(
                    app,
                    json!({
                        "status": status,
                        "percent": 0,
                        "error": e,
                        "currentFile": file.name
                    }),
                );
                return json!({ "success": false, "error": e });
            }
            downloaded_total += dest.metadata().map(|m| m.len()).unwrap_or(file.size);
        }
        emit_download(
            app,
            json!({
                "status": "downloaded",
                "percent": 100,
                "downloadedBytes": downloaded_total,
                "totalBytes": total,
                "speedMBps": 0,
            }),
        );
        json!({ "success": true })
    }

    pub fn cancel_download(&self) -> bool {
        self.cancel.store(true, Ordering::Relaxed);
        true
    }

    pub fn delete_model(&self, model_id: Option<&str>) -> Value {
        let id = resolve_model_id(model_id.unwrap_or(&self.current_id.lock().unwrap()));
        let dir = self.user_data.join("models").join(&id);
        let size = dir_size(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        json!({ "success": true, "freedBytes": size })
    }

    pub fn get_system_stats(&self, device: &str) -> super::catalog::SystemStats {
        self.stats
            .lock()
            .unwrap()
            .get(device, self.loaded.load(Ordering::Relaxed))
    }

    pub fn load_model(&self) {
        let id = self.current_id.lock().unwrap().clone();
        let dir = self.user_data.join("models").join(&id);
        if let (Some(gguf), Some(mmproj)) = (find_gguf(&dir), find_mmproj(&dir)) {
            let device = if has_vulkan_loader() && self.server.is_supported("gpu") {
                "gpu"
            } else {
                "cpu"
            };
            if self.server.ensure_running(&gguf, &mmproj, device).is_ok() {
                self.loaded.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn unload_model(&self) -> bool {
        *self.abort.lock().unwrap() = true;
        self.server.stop();
        self.loaded.store(false, Ordering::Relaxed);
        true
    }

    pub fn infer_vision(&self, payload: Value) -> Value {
        let _guard = self.infer_lock.lock().unwrap();
        *self.abort.lock().unwrap() = false;
        match self.infer_inner(&payload) {
            Ok(suggestions) => {
                let name = self
                    .lookup(&self.current_id.lock().unwrap())
                    .map(|m| m.name)
                    .unwrap_or_else(|| "model".into());
                json!({ "suggestions": suggestions, "model": name })
            }
            Err(e) => json!({ "suggestions": [], "model": "", "error": e }),
        }
    }

    fn infer_inner(&self, payload: &Value) -> Result<Vec<String>, String> {
        let id = resolve_model_id(
            payload
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or(&self.current_id.lock().unwrap()),
        );
        self.set_model(&id);
        let status = self.get_model_status(Some(&id));
        if status.get("status").and_then(|s| s.as_str()) != Some("downloaded") {
            return Err(format!(
                "AI Model is not downloaded. Please open Settings > Local AI and download the model files first."
            ));
        }
        let dir = self.user_data.join("models").join(&id);
        let gguf = find_gguf(&dir)
            .ok_or_else(|| format!("GGUF model file not found in {}", dir.display()))?;
        let mmproj = find_mmproj(&dir);
        // Convert WebP thumbnails / file paths on this worker thread. The webview
        // only sends short paths so it does not hitch on canvas+IPC every name.
        let mut images: Vec<String> = collect_image_inputs(payload, &self.user_data)
            .into_iter()
            .filter_map(|s| prepare_vision_data_url(&s))
            .take(3)
            .collect();
        let ext = payload
            .pointer("/assetInfo/extension")
            .and_then(|v| v.as_str())
            .unwrap_or(".glb");
        let allow_render = payload
            .get("allowRenderFallback")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if images.is_empty() && allow_render {
            if let Some(path) = payload.pointer("/assetInfo/path").and_then(|v| v.as_str()) {
                if crate::jobs::is_preview_active() {
                    // Don't steal the live viewport GPU; caller can retry.
                } else if let Ok((bytes, _)) =
                    crate::viewport3d::generate_model_thumbnail(path, 280, 280)
                {
                    if let Some(url) = bytes_to_compatible_data_url(&bytes) {
                        images.push(url);
                    }
                }
            }
        }
        if images.is_empty() {
            return Err(
                "Could not prepare a thumbnail for the vision model. Generate a thumbnail for this file first."
                    .into(),
            );
        }
        let is_tags = payload.get("mode").and_then(|v| v.as_str()) == Some("tags");
        let system = if is_tags {
            "You are an expert 3D asset cataloger. Identify the physical object purely by its visual appearance and 3D shape. Output strictly a JSON array of 3 to 6 short, lowercase, single-or-two-word descriptive keyword tags covering: the object type, its material or color, and its style or category (e.g. [\"chest\", \"wooden\", \"medieval\", \"container\", \"weathered\"]). No file-name-style phrasing, no other text."
        } else {
            "You are an expert 3D asset taxonomist. Identify the physical object purely by its visual appearance and 3D shape. Output strictly a JSON array of 3 descriptive 3D asset names: [\"name_1\", \"name_2\", \"name_3\"]. No other text."
        };
        let vision = if is_tags {
            format!("Examine the 3D model's visual renders, geometry silhouette, and appearance (format: \"{ext}\"). Identify what physical object this is and generate 3 to 6 short, descriptive keyword tags (object type, material/color, style/category). Output strictly a JSON array of strings.")
        } else {
            format!("Examine the 3D model's visual renders, geometry silhouette, and appearance (format: \"{ext}\"). Identify what physical object this is purely from the visual shape and generate exactly 3 clean, descriptive, concise asset file names (1-3 words each). Output strictly a JSON array of strings: [\"name_1\", \"name_2\", \"name_3\"]")
        };

        let bail = || {
            if *self.abort.lock().unwrap() {
                Err("Generation stopped".to_string())
            } else {
                Ok(())
            }
        };

        if let Some(mm) = mmproj {
            if !images.is_empty() && self.server.is_supported("cpu") {
                let mut device = payload
                    .get("device")
                    .and_then(|v| v.as_str())
                    .unwrap_or("gpu");
                if device == "gpu" && !(has_vulkan_loader() && self.server.is_supported("gpu")) {
                    device = "cpu";
                }
                match self.server.ensure_running(&gguf, &mm, device) {
                    Ok(base) => {
                        if let Some(s) = query_openai(
                            &format!("{base}/v1/chat/completions"),
                            &images,
                            &vision,
                            system,
                            30000,
                        ) {
                            self.loaded.store(true, Ordering::Relaxed);
                            return Ok(s);
                        }
                    }
                    Err(e) => {
                        bail()?;
                        if device == "gpu" {
                            if let Ok(base) = self.server.ensure_running(&gguf, &mm, "cpu") {
                                if let Some(s) = query_openai(
                                    &format!("{base}/v1/chat/completions"),
                                    &images,
                                    &vision,
                                    system,
                                    30000,
                                ) {
                                    self.loaded.store(true, Ordering::Relaxed);
                                    return Ok(s);
                                }
                            }
                        }
                        self.append_error(&format!("Bundled vision server failed: {e}"));
                    }
                }
            }
        }
        bail()?;
        if let Some(s) = query_ollama(&images, &vision, system) {
            return Ok(s);
        }
        bail()?;
        for ep in [
            "http://127.0.0.1:1234/v1/chat/completions",
            "http://127.0.0.1:8080/v1/chat/completions",
        ] {
            if let Some(s) = query_openai(ep, &images, &vision, system, 8000) {
                return Ok(s);
            }
            bail()?;
        }
        Err("Failed to generate names: no vision backend available (download the model and ensure llama-server can start)".into())
    }

    pub fn get_error_log(&self) -> Vec<String> {
        let path = self.user_data.join("ai_download_errors.log");
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .rev()
            .take(200)
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    pub fn clear_error_log(&self) {
        let _ = std::fs::write(self.user_data.join("ai_download_errors.log"), "");
    }

    fn append_error(&self, msg: &str) {
        let path = self.user_data.join("ai_download_errors.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{msg}");
        }
    }

    pub fn add_custom_model(&self, payload: Value) -> Value {
        let name = payload
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let repo_in = payload
            .get("repo")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if repo_in.trim().is_empty() {
            return json!({ "success": false, "error": "Paste a Hugging Face repo id or URL." });
        }
        match inspect_repo(&repo_in) {
            Ok(found) => {
                let id = found.repo.replace('/', "-").to_lowercase();
                if builtin_models()
                    .values()
                    .any(|m| m.repo.eq_ignore_ascii_case(&found.repo) || m.id == id)
                {
                    return json!({
                        "success": false,
                        "error": "That model is already in the built-in catalog."
                    });
                }
                {
                    let custom = self.custom.lock().unwrap();
                    if custom
                        .iter()
                        .any(|m| m.id == id || m.repo.eq_ignore_ascii_case(&found.repo))
                    {
                        return json!({
                            "success": false,
                            "error": "That Hugging Face model is already in your custom list."
                        });
                    }
                }
                let quant = found.quant.clone().unwrap_or_else(|| "GGUF".into());
                let specs = payload
                    .get("specs")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        Some(format!(
                            "Custom GGUF {quant} + mmproj • {:.2} GB{}",
                            found.total_size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
                            found
                                .architecture
                                .as_deref()
                                .map(|a| format!(" • {a}"))
                                .unwrap_or_default()
                        ))
                    });
                let description = payload
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(found.description.clone());
                let model = ModelInfo {
                    id,
                    name: if name.is_empty() {
                        found.name.clone()
                    } else {
                        name
                    },
                    repo: found.repo,
                    description,
                    version: "custom".into(),
                    tag: Some("Custom".into()),
                    specs,
                    is_custom: true,
                    total_size_bytes: found.total_size_bytes,
                    files: found.files,
                };
                self.custom.lock().unwrap().push(model.clone());
                save_custom(&self.user_data, &self.custom.lock().unwrap());
                json!({ "success": true, "model": model })
            }
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub fn remove_custom_model(&self, model_id: &str) -> Value {
        if model_id.is_empty() || model_id == DEFAULT_MODEL_ID {
            return json!({ "success": false, "error": "Cannot remove the built-in model." });
        }
        self.custom.lock().unwrap().retain(|m| m.id != model_id);
        save_custom(&self.user_data, &self.custom.lock().unwrap());
        let dir = self.user_data.join("models").join(model_id);
        let _ = std::fs::remove_dir_all(&dir);
        json!({ "success": true })
    }

    pub fn validate_model_repo(&self, repo: &str) -> Value {
        match inspect_repo(repo) {
            Ok(m) => compatible_to_validate_json(m, true),
            Err(e) => json!({
                "success": false,
                "compatible": false,
                "repo": repo,
                "totalSizeBytes": 0,
                "filesCount": 0,
                "error": e
            }),
        }
    }

    pub fn search_hf_models(&self, query: &str) -> Value {
        match super::downloader::search_compatible_models(query) {
            Ok(models) => json!({ "success": true, "models": models }),
            Err(e) => json!({ "success": false, "models": [], "error": e }),
        }
    }
}

fn emit_download(app: Option<&AppHandle>, payload: Value) {
    if let Some(app) = app {
        let _ = app.emit("ai:downloadProgress", payload);
    }
}

fn compatible_to_validate_json(m: super::downloader::CompatibleModel, success: bool) -> Value {
    json!({
        "success": success,
        "compatible": success,
        "repo": m.repo,
        "modelName": m.name,
        "description": m.description,
        "architecture": m.architecture,
        "pipelineTag": m.pipeline_tag,
        "downloads": m.downloads,
        "likes": m.likes,
        "quant": m.quant,
        "weights": m.weights,
        "mmproj": m.mmproj,
        "totalSizeBytes": m.total_size_bytes,
        "filesCount": m.files.len(),
        "warnings": m.warnings,
    })
}

fn query_openai(
    url: &str,
    images: &[String],
    prompt: &str,
    system: &str,
    timeout_ms: u64,
) -> Option<Vec<String>> {
    let mut content = vec![json!({ "type": "text", "text": prompt })];
    for img in images {
        content.push(json!({ "type": "image_url", "image_url": { "url": img } }));
    }
    let body = json!({
        "model": "local",
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": content }
        ],
        "temperature": 0.2,
        "max_tokens": 120
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .build()
        .ok()?;
    let res = client.post(url).json(&body).send().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = res.json().ok()?;
    let text = v
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or("");
    parse_suggestions(text)
}

fn query_ollama(images: &[String], prompt: &str, system: &str) -> Option<Vec<String>> {
    let body = json!({
        "model": "llava",
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": prompt, "images": images.iter().filter_map(|s| s.split(',').nth(1)).collect::<Vec<_>>() }
        ],
        "stream": false
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(8000))
        .build()
        .ok()?;
    let res = client
        .post("http://127.0.0.1:11434/api/chat")
        .json(&body)
        .send()
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = res.json().ok()?;
    let text = v
        .pointer("/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or("");
    parse_suggestions(text)
}

fn parse_suggestions(text: &str) -> Option<Vec<String>> {
    let trimmed = text.trim().trim_matches('`');
    let json_part = if let Some(start) = trimmed.find('[') {
        if let Some(end) = trimmed.rfind(']') {
            &trimmed[start..=end]
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(json_part) {
        let cleaned: Vec<String> = arr.into_iter().filter(|s| !s.trim().is_empty()).collect();
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    let parts: Vec<String> = trimmed
        .split(|c| c == '\n' || c == ',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty() && s != "[" && s != "]")
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

fn find_gguf(dir: &Path) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("gguf"))
                .unwrap_or(false)
        })
        .filter(|p| {
            !p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .contains("mmproj")
        })
        .collect();
    files.sort();
    files.pop()
}

fn find_mmproj(dir: &Path) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    rd.flatten().map(|e| e.path()).find(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
            .contains("mmproj")
    })
}

fn dir_size(dir: &Path) -> u64 {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    let k = 1024f64;
    let sizes = ["B", "KB", "MB", "GB", "TB"];
    let i = (bytes as f64).log(k).floor() as usize;
    format!(
        "{:.2} {}",
        bytes as f64 / k.powi(i as i32),
        sizes[i.min(sizes.len() - 1)]
    )
}

fn prune_removed(user_data: &Path) {
    for id in removed_model_ids() {
        let _ = std::fs::remove_dir_all(user_data.join("models").join(id));
    }
}

fn load_custom(user_data: &Path) -> Vec<ModelInfo> {
    let p = user_data.join("custom_models.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_custom(user_data: &Path, models: &[ModelInfo]) {
    let p = user_data.join("custom_models.json");
    if let Ok(s) = serde_json::to_string_pretty(models) {
        let _ = std::fs::write(p, s);
    }
}
