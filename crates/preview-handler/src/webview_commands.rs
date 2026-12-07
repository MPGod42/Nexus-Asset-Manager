use crate::settings::ShadingMode;
use nexus_vk::LightingPreset;

#[derive(Debug, Clone, PartialEq)]
pub enum PreviewMessage {
    Boot,
    Ready,
    Ui { category: Option<String> },
    Load,
    Error(String),
    Shading(ShadingMode),
    Lighting(LightingPreset),
    Grid(bool),
    AutoRotate(bool),
    Orbit { x: f32, y: f32 },
    Pan { x: f32, y: f32 },
    Zoom(i32),
    ResetCamera,
}

pub fn parse_web_message(raw: &str) -> Option<PreviewMessage> {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return None;
    };
    if let serde_json::Value::String(inner) = value {
        value = serde_json::from_str(&inner).ok()?;
    }
    let kind = value
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let command = value
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    match kind {
        "nexus-preview" => match command {
            "boot" => Some(PreviewMessage::Boot),
            "ready" => Some(PreviewMessage::Ready),
            "ui" => Some(PreviewMessage::Ui {
                category: value
                    .get("payload")
                    .or_else(|| value.get("value"))
                    .and_then(|p| p.get("category"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            }),
            "load" => Some(PreviewMessage::Load),
            "error" => {
                let payload = value.get("payload").or_else(|| value.get("value"));
                let msg = payload
                    .and_then(|p| {
                        p.as_str()
                            .map(|s| s.to_string())
                            .or_else(|| {
                                p.get("message")
                                    .and_then(|m| m.as_str())
                                    .map(|m| {
                                        let extra = p
                                            .get("url")
                                            .and_then(|u| u.as_str())
                                            .or_else(|| p.get("path").and_then(|u| u.as_str()));
                                        match extra {
                                            Some(e) => format!("{m} ({e})"),
                                            None => m.to_string(),
                                        }
                                    })
                            })
                    })
                    .unwrap_or_else(|| "unknown preview error".to_string());
                Some(PreviewMessage::Error(msg))
            }
            _ => None,
        },
        "nexus-3d" => match command {
            "shading" => {
                let mode = match value.get("value").and_then(|v| v.as_str()) {
                    Some("wireframe") => ShadingMode::Wireframe,
                    Some("normals") => ShadingMode::Normals,
                    Some("clay") => ShadingMode::Clay,
                    _ => ShadingMode::Shaded,
                };
                Some(PreviewMessage::Shading(mode))
            }
            "lighting" => value
                .get("value")
                .and_then(|v| v.as_str())
                .map(|name| PreviewMessage::Lighting(LightingPreset::from_name(name))),
            "grid" => value
                .get("value")
                .and_then(|v| v.as_bool())
                .map(PreviewMessage::Grid),
            "autoRotate" => value
                .get("value")
                .and_then(|v| v.as_bool())
                .map(PreviewMessage::AutoRotate),
            "orbit" | "pan" => {
                let x = value
                    .get("value")
                    .and_then(|v| v.get("x"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let y = value
                    .get("value")
                    .and_then(|v| v.get("y"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                if command == "pan" {
                    Some(PreviewMessage::Pan { x, y })
                } else {
                    Some(PreviewMessage::Orbit { x, y })
                }
            }
            "zoom" => Some(PreviewMessage::Zoom(
                value.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0) as i32,
            )),
            "resetCamera" => Some(PreviewMessage::ResetCamera),
            _ => None,
        },
        _ => None,
    }
}
