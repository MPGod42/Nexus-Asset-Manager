use std::path::{Path, PathBuf};

use crate::mime::category_for_ext;
use crate::paths::drag_icons_dir;

pub fn init_drag_icons(data_dir: &Path) {
    let dir = drag_icons_dir(data_dir);
    let _ = std::fs::create_dir_all(&dir);
    let configs: &[(&str, u8, u8, u8)] = &[
        ("3d", 14, 165, 233),
        ("audio", 245, 158, 11),
        ("video", 244, 63, 94),
        ("document", 139, 92, 246),
        ("code", 16, 185, 129),
        ("default", 59, 130, 246),
    ];
    for (key, r, g, b) in configs {
        let path = dir.join(format!("drag_{key}.png"));
        if !path.exists() {
            if let Ok(buf) = encode_png(64, 64, *r, *g, *b) {
                let _ = std::fs::write(path, buf);
            }
        }
    }
}

pub fn get_drag_icon_path(data_dir: &Path, file_path: &Path) -> PathBuf {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "ico") && file_path.exists() {
        return file_path.to_path_buf();
    }
    let cat = match category_for_ext(&ext) {
        "3d" => "3d",
        "audio" => "audio",
        "video" => "video",
        "document" => "document",
        "code" => "code",
        _ => "default",
    };
    drag_icons_dir(data_dir).join(format!("drag_{cat}.png"))
}

fn encode_png(width: u32, height: u32, r: u8, g: u8, b: u8) -> Result<Vec<u8>, png::EncodingError> {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let dx = x.min(width - 1 - x);
            let dy = y.min(height - 1 - y);
            let is_corner = dx < 5 && dy < 5 && dx * dx + dy * dy < 16;
            if is_corner {
                pixels[i] = 0;
                pixels[i + 1] = 0;
                pixels[i + 2] = 0;
                pixels[i + 3] = 0;
            } else {
                pixels[i] = r;
                pixels[i + 1] = g;
                pixels[i + 2] = b;
                pixels[i + 3] = 255;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
    }
    Ok(out)
}

pub fn open_with_dialog(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32.exe")
            .args(["shell32.dll,OpenAs_RunDLL", &path.to_string_lossy()])
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}
