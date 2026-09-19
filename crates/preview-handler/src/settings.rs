use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use once_cell::sync::Lazy;

use crate::log;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum ShadingMode {
    Shaded = 0,
    Wireframe = 2,
    Normals = 3,
    Clay = 4,
}

struct SettingsState {
    shading: ShadingMode,
    loaded: bool,
}

static STATE: Lazy<Mutex<SettingsState>> = Lazy::new(|| {
    Mutex::new(SettingsState {
        shading: ShadingMode::Shaded,
        loaded: false,
    })
});

fn cfg_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir());
    base.join("NexusAssetManager").join("explorer-preview.cfg")
}

fn parse(value: &str) -> ShadingMode {
    match value.trim().to_ascii_lowercase().as_str() {
        "wireframe" | "wire" => ShadingMode::Wireframe,
        "normals" => ShadingMode::Normals,
        "clay" => ShadingMode::Clay,
        _ => ShadingMode::Shaded,
    }
}

fn to_name(mode: ShadingMode) -> &'static str {
    match mode {
        ShadingMode::Wireframe => "wireframe",
        ShadingMode::Normals => "normals",
        ShadingMode::Clay => "clay",
        ShadingMode::Shaded => "shaded",
    }
}

fn ensure_loaded(state: &mut SettingsState) {
    if state.loaded {
        return;
    }
    state.loaded = true;
    let path = cfg_path();
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return,
    };
    let text = text.trim();
    let value = match text.find('=') {
        Some(eq) => &text[eq + 1..],
        None => text,
    };
    state.shading = parse(value);
}

pub fn shading() -> ShadingMode {
    let mut state = match STATE.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    ensure_loaded(&mut state);
    state.shading
}

pub fn set_shading(mode: ShadingMode) {
    {
        let mut state = match STATE.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        state.shading = mode;
        state.loaded = true;
    }
    let path = cfg_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(ex) = fs::write(&path, format!("shading={}", to_name(mode))) {
        log::write(&format!("Preview settings save failed: {ex}"));
    }
}
