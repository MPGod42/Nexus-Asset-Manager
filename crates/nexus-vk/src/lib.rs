mod camera;
mod gpu;
mod loader;
pub mod log;
mod mesh;
mod thumbnail;
mod types;
mod viewport;

pub use camera::{camera_matrices, Matrix, OrbitCamera};
pub use loader::{load, load_from_bytes};
pub use mesh::{Mat4, MeshData, MeshPart, MeshTexture};
pub use thumbnail::{mesh_stats, render_angles, render_default_view, render_file};
pub use types::{LightingPreset, MeshStats, RgbaImage, ShadingMode};
pub use viewport::{OffscreenRenderer, VkViewport};

pub fn vulkan_available() -> bool {
    unsafe { ash::Entry::load().is_ok() }
}
