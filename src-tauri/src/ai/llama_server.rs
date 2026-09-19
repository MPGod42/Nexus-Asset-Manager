use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const LLAMA_CPP_TAG: &str = "b10566";
const DEFAULT_PORT: u16 = 8734;
const GPU_MARKER: &str = "ggml-vulkan.dll";
const INTEGRITY_FILE: &str = ".nexus-runtime.sha256";
const GPU_ASSET: &str = "llama-b10566-bin-win-vulkan-x64.zip";
const GPU_ARCHIVE_SHA256: &str = "68e15a0a0d07df55a695ec4d81465cf57400431d54ae19fadcb51dc919724042";
const CPU_ASSET: &str = "llama-b10566-bin-win-cpu-x64.zip";
const CPU_ARCHIVE_SHA256: &str = "594f822c829ea097e1f0528a2b5b9f9953dd00254b48c44438104ddfb87a1ab9";

pub struct LlamaServerManager {
    user_data: PathBuf,
    resource_dir: Mutex<PathBuf>,
    proc: Arc<Mutex<Option<Child>>>,
    active_key: Mutex<Option<String>>,
    port: u16,
}

impl LlamaServerManager {
    pub fn new(user_data: PathBuf, resource_dir: PathBuf) -> Self {
        Self {
            user_data,
            resource_dir: Mutex::new(resource_dir),
            proc: Arc::new(Mutex::new(None)),
            active_key: Mutex::new(None),
            port: DEFAULT_PORT,
        }
    }

    pub fn set_resource_dir(&self, dir: PathBuf) {
        *self.resource_dir.lock().unwrap() = dir;
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn is_supported(&self, device: &str) -> bool {
        match device {
            "gpu" => cfg!(windows) && cfg!(target_arch = "x86_64"),
            _ => true,
        }
    }

    fn server_name() -> &'static str {
        if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        }
    }

    fn is_vulkan_runtime(dir: &Path) -> bool {
        Self::is_runtime_dir(dir, GPU_ASSET, GPU_ARCHIVE_SHA256) && dir.join(GPU_MARKER).exists()
    }

    fn is_runtime_dir(dir: &Path, asset: &str, sha256: &str) -> bool {
        dir.join(Self::server_name()).is_file()
            && std::fs::read_to_string(dir.join(INTEGRITY_FILE))
                .map(|manifest| manifest.trim() == format!("{sha256}  {asset}"))
                .unwrap_or(false)
    }

    fn gpu_runtime_dir(&self) -> PathBuf {
        let resource_dir = self.resource_dir.lock().unwrap().clone();
        let candidates = [
            resource_dir.join("llama-runtime-gpu"),
            PathBuf::from("vendor/llama-runtime-gpu"),
            std::env::current_dir()
                .unwrap_or_default()
                .join("vendor/llama-runtime-gpu"),
        ];
        for c in candidates {
            if Self::is_vulkan_runtime(&c) {
                return c;
            }
        }
        self.user_data.join("llama-runtime-vulkan")
    }

    fn runtime_dir(&self, device: &str) -> PathBuf {
        if device == "gpu" {
            self.gpu_runtime_dir()
        } else {
            self.user_data.join("llama-runtime")
        }
    }

    pub fn is_runtime_installed(&self, device: &str) -> bool {
        if device == "gpu" {
            Self::is_vulkan_runtime(&self.gpu_runtime_dir())
        } else {
            Self::is_runtime_dir(&self.runtime_dir(device), CPU_ASSET, CPU_ARCHIVE_SHA256)
        }
    }

    pub fn ensure_runtime(
        &self,
        device: &str,
        mut on_progress: impl FnMut(u32),
    ) -> Result<(), String> {
        if self.is_runtime_installed(device) {
            return Ok(());
        }
        let (asset, expected_sha256) = if device == "gpu" {
            (GPU_ASSET, GPU_ARCHIVE_SHA256)
        } else {
            (CPU_ASSET, CPU_ARCHIVE_SHA256)
        };
        let dir = self.runtime_dir(device);
        let staging = dir.with_extension("staging");
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let url = format!(
            "https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_CPP_TAG}/{asset}"
        );
        let archive = staging.join(asset);
        crate::ai::downloader::download_file(
            &url,
            &archive,
            None,
            &std::sync::atomic::AtomicBool::new(false),
            |d, t| {
                if t > 0 {
                    on_progress(((d as f64 / t as f64) * 100.0) as u32);
                }
            },
        )?;
        crate::ai::downloader::verify_sha256_file(&archive, expected_sha256)?;
        extract_zip(&archive, &staging)?;
        let _ = std::fs::remove_file(&archive);
        flatten(&staging, Self::server_name());
        if device == "gpu" {
            flatten(&staging, GPU_MARKER);
        }
        std::fs::write(
            staging.join(INTEGRITY_FILE),
            format!("{expected_sha256}  {asset}\n"),
        )
        .map_err(|e| e.to_string())?;
        let ready = if device == "gpu" {
            Self::is_vulkan_runtime(&staging)
        } else {
            Self::is_runtime_dir(&staging, asset, expected_sha256)
        };
        if !ready {
            return Err("llama-server runtime was not found after extract".into());
        }
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::rename(&staging, &dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn ensure_running(
        &self,
        gguf: &Path,
        mmproj: &Path,
        device: &str,
    ) -> Result<String, String> {
        let key = format!("{}|{}|{device}", gguf.display(), mmproj.display());
        if self.active_key.lock().unwrap().as_deref() == Some(key.as_str()) && self.is_alive() {
            return Ok(self.base_url());
        }
        self.stop();
        self.ensure_runtime(device, |_| {})?;
        let exe = self.runtime_dir(device).join(Self::server_name());
        let ngl = if device == "gpu" { "999" } else { "0" };
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().saturating_sub(2).max(2))
            .unwrap_or(4);
        let mut cmd = Command::new(&exe);
        cmd.args([
            "-m",
            &gguf.to_string_lossy(),
            "--mmproj",
            &mmproj.to_string_lossy(),
            "--port",
            &self.port.to_string(),
            "--host",
            "127.0.0.1",
            "--ctx-size",
            "4096",
            "-ngl",
            ngl,
            "--threads",
            &threads.to_string(),
        ])
        .current_dir(self.runtime_dir(device))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Hidden + below-normal so bulk naming cannot starve the webview.
            cmd.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(out) = stdout {
            let ready2 = ready.clone();
            thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().flatten() {
                    let l = line.to_lowercase();
                    if l.contains("server is listening")
                        || l.contains("http server listening")
                        || l.contains("starting the main loop")
                    {
                        ready2.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) {
            if ready.load(std::sync::atomic::Ordering::Relaxed) || health_ok(self.port) {
                *self.proc.lock().unwrap() = Some(child);
                *self.active_key.lock().unwrap() = Some(key);
                return Ok(self.base_url());
            }
            if let Ok(Some(_)) = child.try_wait() {
                return Err("llama-server exited during startup".into());
            }
            thread::sleep(Duration::from_millis(200));
        }
        let _ = child.kill();
        Err("llama-server startup timed out".into())
    }

    fn is_alive(&self) -> bool {
        let mut g = self.proc.lock().unwrap();
        if let Some(child) = g.as_mut() {
            match child.try_wait() {
                Ok(None) => true,
                _ => {
                    *g = None;
                    false
                }
            }
        } else {
            false
        }
    }

    pub fn stop(&self) {
        let mut g = self.proc.lock().unwrap();
        if let Some(mut child) = g.take() {
            let _ = child.kill();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        *self.active_key.lock().unwrap() = None;
    }
}

impl Drop for LlamaServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn health_ok(port: u16) -> bool {
    let url = format!("http://127.0.0.1:{port}/health");
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()
        .ok()
        .and_then(|c| c.get(url).send().ok())
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn flatten(dir: &Path, marker: &str) {
    if dir.join(marker).exists() {
        return;
    }
    if let Some(found) = find_named(dir, marker, 4) {
        let src = found.parent().unwrap_or(dir);
        if src == dir {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(src) {
            for e in rd.flatten() {
                let to = dir.join(e.file_name());
                if !to.exists() {
                    let _ = std::fs::rename(e.path(), to);
                }
            }
        }
    }
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    zip.extract(dest).map_err(|e| e.to_string())
}

fn find_named(root: &Path, name: &str, depth: i32) -> Option<PathBuf> {
    if depth < 0 {
        return None;
    }
    let rd = std::fs::read_dir(root).ok()?;
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        if e.file_type().map(|t| t.is_file()).unwrap_or(false) && e.file_name() == name {
            return Some(e.path());
        }
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            dirs.push(e.path());
        }
    }
    for d in dirs {
        if let Some(p) = find_named(&d, name, depth - 1) {
            return Some(p);
        }
    }
    None
}
