#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(i32)]
pub enum ShadingMode {
    #[default]
    Shaded = 0,
    Wireframe = 2,
    Normals = 3,
    Clay = 4,
}

impl ShadingMode {
    pub fn from_name(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "wireframe" | "wire" => Self::Wireframe,
            "normals" => Self::Normals,
            "clay" => Self::Clay,
            _ => Self::Shaded,
        }
    }

    pub fn as_name(self) -> &'static str {
        match self {
            Self::Wireframe => "wireframe",
            Self::Normals => "normals",
            Self::Clay => "clay",
            Self::Shaded => "shaded",
        }
    }

    pub fn shader_mode(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(i32)]
pub enum LightingPreset {
    #[default]
    Studio = 0,
    Sunset = 1,
    Cyberpunk = 2,
    Flat = 3,
}

impl LightingPreset {
    pub fn from_name(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "sunset" => Self::Sunset,
            "cyberpunk" => Self::Cyberpunk,
            "flat" => Self::Flat,
            _ => Self::Studio,
        }
    }

    pub fn as_name(self) -> &'static str {
        match self {
            Self::Sunset => "sunset",
            Self::Cyberpunk => "cyberpunk",
            Self::Flat => "flat",
            Self::Studio => "studio",
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PushConsts {
    pub mode: i32,
    pub lighting: i32,
    pub _p1: i32,
    pub _p2: i32,
    pub base_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MatricesUbo {
    pub wvp: [f32; 16],
    pub wv: [f32; 16],
}

#[derive(Clone, Debug, Default)]
pub struct MeshStats {
    pub triangles: u32,
    pub vertices: u32,
    pub mesh_count: u32,
    pub bounds_x: f32,
    pub bounds_y: f32,
    pub bounds_z: f32,
    pub radius: f32,
    pub label: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    pub fn to_data_url_png(&self) -> Result<String, String> {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer
                .write_image_data(&self.rgba)
                .map_err(|e| e.to_string())?;
        }
        use std::fmt::Write as _;
        let mut out = String::from("data:image/png;base64,");
        // lightweight base64
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut i = 0;
        while i < png_bytes.len() {
            let b0 = png_bytes[i];
            let b1 = if i + 1 < png_bytes.len() {
                png_bytes[i + 1]
            } else {
                0
            };
            let b2 = if i + 2 < png_bytes.len() {
                png_bytes[i + 2]
            } else {
                0
            };
            let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
            let _ = write!(
                &mut out,
                "{}{}{}{}",
                T[((triple >> 18) & 63) as usize] as char,
                T[((triple >> 12) & 63) as usize] as char,
                if i + 1 < png_bytes.len() {
                    T[((triple >> 6) & 63) as usize] as char
                } else {
                    '='
                },
                if i + 2 < png_bytes.len() {
                    T[(triple & 63) as usize] as char
                } else {
                    '='
                }
            );
            i += 3;
        }
        Ok(out)
    }
}
