use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFileSpec {
    pub name: String,
    pub size: u64,
    /// Path inside the Hugging Face repo when it differs from the local filename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub repo: String,
    pub description: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specs: Option<String>,
    #[serde(default)]
    pub is_custom: bool,
    pub total_size_bytes: u64,
    pub files: Vec<ModelFileSpec>,
}

pub const DEFAULT_MODEL_ID: &str = "qwen3-vl-2b-instruct";

pub fn builtin_models() -> HashMap<String, ModelInfo> {
    let mut m = HashMap::new();
    m.insert(
        DEFAULT_MODEL_ID.into(),
        ModelInfo {
            id: DEFAULT_MODEL_ID.into(),
            name: "Qwen3-VL 2B Instruct".into(),
            repo: "Qwen/Qwen3-VL-2B-Instruct-GGUF".into(),
            description: "Best benchmark result: correctly named all five reference assets, with clean, distinct 3-name output every time.".into(),
            version: "1.0".into(),
            tag: Some("Recommended".into()),
            specs: Some("2.0B Parameters • GGUF Q4_K_M + mmproj F16 • llama.cpp vision server • ~1.4s/request warm".into()),
            is_custom: false,
            total_size_bytes: 1_926_804_800,
            files: vec![
                ModelFileSpec {
                    name: "Qwen3VL-2B-Instruct-Q4_K_M.gguf".into(),
                    size: 1_107_409_952,
                    remote_path: None,
                },
                ModelFileSpec {
                    name: "mmproj-Qwen3VL-2B-Instruct-F16.gguf".into(),
                    size: 819_394_848,
                    remote_path: None,
                },
            ],
        },
    );
    m
}

pub fn removed_model_ids() -> &'static [&'static str] {
    &[
        "smolvlm2-500m-video-instruct",
        "smolvlm-256m-instruct",
        "lfm2-vl-450m",
        "qwen3-vl-4b-instruct",
        "qwen2.5-0.5b-instruct",
        "qwen2.5-1.5b-instruct",
        "qwen2.5-3b-instruct",
    ]
}

pub fn resolve_model_id(id: &str) -> String {
    let aliases = [
        "fastvlm-0.5b",
        "florence-2-base",
        "qwen2-vl-2b",
        "qwen3-vl-2b",
        "qwen3-vl-4b",
        "qwen2.5-vl-3b",
        "qwen2.5-vl-7b",
        "spatial-ssrl-qwen3vl-4b",
        "qwen2.5-1.5b-instruct",
        "qwen2.5-0.5b-instruct",
        "qwen2.5-3b-instruct",
    ];
    if aliases.contains(&id) || removed_model_ids().contains(&id) {
        return DEFAULT_MODEL_ID.into();
    }
    if id.is_empty() {
        DEFAULT_MODEL_ID.into()
    } else {
        id.to_string()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStats {
    pub device: String,
    pub device_name: String,
    pub usage_percent: f64,
    pub memory_used_gb: f64,
    pub memory_total_gb: f64,
    pub memory_percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_simulated: Option<bool>,
}
