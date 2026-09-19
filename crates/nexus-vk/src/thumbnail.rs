use crate::camera::OrbitCamera;
use crate::loader;
use crate::mesh::MeshData;
use crate::types::{MeshStats, RgbaImage};
use crate::viewport::OffscreenRenderer;

pub fn mesh_stats(mesh: &MeshData) -> MeshStats {
    MeshStats {
        triangles: mesh.triangle_count() as u32,
        vertices: mesh.vertex_count() as u32,
        mesh_count: 1u32.max(mesh.mesh_count.max(0) as u32),
        bounds_x: mesh.bounds_x(),
        bounds_y: mesh.bounds_y(),
        bounds_z: mesh.bounds_z(),
        radius: mesh.radius,
        label: mesh.label.clone(),
        error: mesh.error.clone(),
    }
}

pub fn render_file(
    path: &str,
    width: u32,
    height: u32,
    yaw: f32,
    pitch: f32,
    zoom: f32,
) -> Result<(RgbaImage, MeshStats), String> {
    let mesh = loader::load(path);
    if let Some(err) = &mesh.error {
        if !mesh.has_geometry() {
            return Err(err.clone());
        }
    }
    if !mesh.has_geometry() {
        return Err("No mesh data in file".into());
    }
    let stats = mesh_stats(&mesh);
    let mut renderer = OffscreenRenderer::new()?;
    renderer.set_mesh(mesh)?;
    let rgba = renderer.render_rgba(
        width,
        height,
        OrbitCamera {
            yaw,
            pitch,
            zoom,
            ..OrbitCamera::default()
        },
    )?;
    Ok((
        RgbaImage {
            width: width.max(8),
            height: height.max(8),
            rgba,
        },
        stats,
    ))
}

pub fn render_default_view(
    path: &str,
    width: u32,
    height: u32,
) -> Result<(RgbaImage, MeshStats), String> {
    render_file(path, width, height, 0.65, 0.45, 1.0)
}

pub fn render_angles(
    path: &str,
    width: u32,
    height: u32,
) -> Result<(Vec<RgbaImage>, MeshStats), String> {
    let mesh = loader::load(path);
    if !mesh.has_geometry() {
        return Err(mesh.error.unwrap_or_else(|| "No mesh data in file".into()));
    }
    let stats = mesh_stats(&mesh);
    let mut renderer = OffscreenRenderer::new()?;
    renderer.set_mesh(mesh)?;
    let yaws = [
        0.65,
        0.65 + std::f32::consts::TAU / 3.0,
        0.65 + 2.0 * std::f32::consts::TAU / 3.0,
    ];
    let mut images = Vec::new();
    for yaw in yaws {
        let rgba = renderer.render_rgba(
            width,
            height,
            OrbitCamera {
                yaw,
                pitch: 0.45,
                zoom: 1.0,
                ..OrbitCamera::default()
            },
        )?;
        images.push(RgbaImage {
            width: width.max(8),
            height: height.max(8),
            rgba,
        });
    }
    Ok((images, stats))
}
