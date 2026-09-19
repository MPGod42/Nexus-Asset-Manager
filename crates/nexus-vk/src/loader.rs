use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::thread;

use serde_json::{Map, Value};

use crate::log;
use crate::mesh::{Mat4, MeshData, MeshPart, MeshTexture};

pub fn load(path: &str) -> MeshData {
    let label = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string();
    let mut mesh = MeshData::with_label(label);
    if path.trim().is_empty() || !Path::new(path).is_file() {
        mesh.error = Some("File not found".into());
        return mesh;
    }
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let result = match ext.as_str() {
        "glb" => load_glb(path, &mut mesh),
        "gltf" => load_gltf_file(path, &mut mesh),
        "obj" => load_obj(path, &mut mesh),
        "stl" => load_stl(path, &mut mesh),
        "ply" => load_ply(path, &mut mesh),
        other => {
            mesh.error = Some(format!(
                "{} preview is not available yet",
                other.to_ascii_uppercase()
            ));
            Ok(())
        }
    };
    if let Err(ex) = result {
        mesh.error = Some("Could not load model".into());
        mesh.positions.clear();
        mesh.indices.clear();
        log::write(&format!("Load failed: {ex}"));
    }
    if mesh.has_geometry() {
        mesh.compute_bounds();
        mesh.ensure_normals();
        if mesh.mesh_count <= 0 {
            mesh.mesh_count = 1;
        }
        if mesh.parts.is_empty() {
            mesh.parts.push(MeshPart::new(0, mesh.indices.len() as i32));
        }
        mesh.pack_for_gpu();
    } else if mesh.error.is_none() {
        mesh.error = Some("No mesh data in file".into());
    }
    mesh
}

pub fn load_from_bytes(data: &[u8], file_name: &str) -> MeshData {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_else(|| ".bin".into());
    let temp = std::env::temp_dir().join(format!("nexus-preview-{}{ext}", uuid_simple()));
    let write_ok = fs::write(&temp, data);
    if write_ok.is_err() {
        let mut mesh = MeshData::with_label(file_name);
        mesh.error = Some("Could not load model".into());
        return mesh;
    }
    let mut mesh = load(&temp.to_string_lossy());
    mesh.label = Path::new(file_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(file_name)
        .to_string();
    let _ = fs::remove_file(&temp);
    mesh
}

fn uuid_simple() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{t:x}")
}

fn load_glb(path: &str, mesh: &mut MeshData) -> Result<(), String> {
    let file = fs::read(path).map_err(|e| e.to_string())?;
    if file.len() < 20 || u32_le(&file, 0) != 0x46546C67 {
        return Err("Not a GLB file".into());
    }
    let mut offset = 12usize;
    let mut json: Option<(usize, usize)> = None;
    let mut bin: Option<(usize, usize)> = None;
    while offset + 8 <= file.len() {
        let chunk_len = i32_le(&file, offset) as usize;
        let chunk_type = i32_le(&file, offset + 4);
        offset += 8;
        if offset + chunk_len > file.len() {
            break;
        }
        if chunk_type == 0x4E4F534A {
            json = Some((offset, chunk_len));
        } else if chunk_type == 0x004E4942 {
            bin = Some((offset, chunk_len));
        }
        offset += chunk_len;
    }
    let (json_off, json_len) = json.ok_or_else(|| "GLB missing JSON chunk".to_string())?;
    let json = String::from_utf8_lossy(&file[json_off..json_off + json_len]);
    let bin = bin.map(|(off, len)| &file[off..off + len]);
    let base = Path::new(path).parent().map(|p| p.to_path_buf());
    parse_gltf(json.as_ref(), bin, base.as_deref(), mesh)
}

fn load_gltf_file(path: &str, mesh: &mut MeshData) -> Result<(), String> {
    let json = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let base = Path::new(path).parent().map(|p| p.to_path_buf());
    parse_gltf(&json, None, base.as_deref(), mesh)
}

struct GltfBuild<'a> {
    meshes: &'a [Value],
    accessors: &'a [Value],
    buffer_views: &'a [Value],
    buffers: Vec<Cow<'a, [u8]>>,
    materials: &'a [Value],
    textures: &'a [Value],
    images: &'a [Value],
    base_dir: PathBuf,
    positions: Vec<f32>,
    normals: Vec<f32>,
    uvs: Vec<f32>,
    indices: Vec<i32>,
    parts: Vec<MeshPart>,
    loaded: Vec<MeshTexture>,
    needed_images: HashSet<i32>,
    mesh_count: i32,
}

fn parse_gltf(
    json: &str,
    glb_bin: Option<&[u8]>,
    base_dir: Option<&Path>,
    mesh: &mut MeshData,
) -> Result<(), String> {
    let root: Value = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|_| "Invalid glTF JSON".to_string())?;
    let root_obj = root
        .as_object()
        .ok_or_else(|| "Invalid glTF JSON".to_string())?;
    let meshes = as_slice(root_obj.get("meshes"));
    if meshes.is_empty() {
        return Err("glTF has no meshes".into());
    }
    let accessors = as_slice(root_obj.get("accessors"));
    let buffer_views = as_slice(root_obj.get("bufferViews"));
    let nodes = as_slice(root_obj.get("nodes"));
    let scenes = as_slice(root_obj.get("scenes"));
    let mut build = GltfBuild {
        meshes,
        accessors,
        buffer_views,
        buffers: load_gltf_buffers(root_obj, glb_bin, base_dir),
        materials: as_slice(root_obj.get("materials")),
        textures: as_slice(root_obj.get("textures")),
        images: as_slice(root_obj.get("images")),
        base_dir: base_dir.unwrap_or_else(|| Path::new("")).to_path_buf(),
        positions: Vec::with_capacity(4096),
        normals: Vec::with_capacity(4096),
        uvs: Vec::with_capacity(4096),
        indices: Vec::with_capacity(4096),
        parts: Vec::new(),
        loaded: Vec::new(),
        needed_images: HashSet::new(),
        mesh_count: 0,
    };
    let mut walked = false;
    if !nodes.is_empty() && !scenes.is_empty() {
        let mut scene_index = get_int_obj(root_obj, "scene", 0);
        if scene_index < 0 || scene_index as usize >= scenes.len() {
            scene_index = 0;
        }
        if let Some(scene) = scenes.get(scene_index as usize).and_then(|s| s.as_object()) {
            let scene_nodes = as_int_list(scene.get("nodes"));
            if !scene_nodes.is_empty() {
                walked = true;
                for node_index in scene_nodes {
                    walk_node(&nodes, &mut build, node_index, Mat4::identity());
                }
            }
        }
    }
    if !walked || build.indices.is_empty() {
        build.mesh_count = 0;
        build.positions.clear();
        build.normals.clear();
        build.uvs.clear();
        build.indices.clear();
        build.parts.clear();
        for m in 0..build.meshes.len() {
            add_mesh(&mut build, m as i32, Mat4::identity());
        }
    }
    finalize_gltf_textures(&mut build);
    mesh.positions = build.positions;
    mesh.indices = build.indices;
    mesh.tex_coords = build.uvs;
    mesh.mesh_count = build.mesh_count;
    mesh.parts = build.parts;
    mesh.textures = build.loaded;
    let any_normal = build.normals.iter().any(|n| n.abs() > 1e-8);
    if any_normal && build.normals.len() == mesh.positions.len() {
        mesh.normals = build.normals;
    }
    Ok(())
}

fn load_gltf_buffers<'a>(
    root: &'a Map<String, Value>,
    glb_bin: Option<&'a [u8]>,
    base_dir: Option<&Path>,
) -> Vec<Cow<'a, [u8]>> {
    let mut result = Vec::new();
    let buffers = as_slice(root.get("buffers"));
    if buffers.is_empty() {
        if let Some(bin) = glb_bin {
            result.push(Cow::Borrowed(bin));
        }
        return result;
    }
    for item in buffers {
        let Some(buffer) = item.as_object() else {
            result.push(Cow::Borrowed(&[]));
            continue;
        };
        let uri = buffer.get("uri").and_then(|v| v.as_str()).unwrap_or("");
        if uri.is_empty() {
            result.push(Cow::Borrowed(glb_bin.unwrap_or(&[])));
            continue;
        }
        if uri.len() >= 5 && uri[..5].eq_ignore_ascii_case("data:") {
            result.push(Cow::Owned(decode_data_uri(uri).unwrap_or_default()));
            continue;
        }
        let file_path = join_uri(base_dir, uri);
        result.push(Cow::Owned(fs::read(&file_path).unwrap_or_default()));
    }
    result
}

fn walk_node(nodes: &[Value], build: &mut GltfBuild, node_index: i32, parent: Mat4) {
    if node_index < 0 || node_index as usize >= nodes.len() {
        return;
    }
    let Some(node) = nodes[node_index as usize].as_object() else {
        return;
    };
    let local = node_matrix(node);
    let world = parent.multiply(local);
    if node.contains_key("mesh") {
        add_mesh(build, get_int_obj(node, "mesh", 0), world);
    }
    for child in as_int_list(node.get("children")) {
        walk_node(nodes, build, child, world);
    }
}

fn node_matrix(node: &Map<String, Value>) -> Mat4 {
    if let Some(matrix) = as_float_array(node.get("matrix")) {
        if matrix.len() == 16 {
            return Mat4::from_column_major(&matrix);
        }
    }
    let t = as_float_array(node.get("translation")).unwrap_or_else(|| vec![0.0, 0.0, 0.0]);
    let r = as_float_array(node.get("rotation")).unwrap_or_else(|| vec![0.0, 0.0, 0.0, 1.0]);
    let s = as_float_array(node.get("scale")).unwrap_or_else(|| vec![1.0, 1.0, 1.0]);
    let t = pad3(&t);
    let r = pad4(&r);
    let s = pad3(&s);
    Mat4::from_trs(&t, &r, &s)
}

fn pad3(v: &[f32]) -> [f32; 3] {
    [
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
        v.get(2).copied().unwrap_or(0.0),
    ]
}
fn pad4(v: &[f32]) -> [f32; 4] {
    [
        v.first().copied().unwrap_or(0.0),
        v.get(1).copied().unwrap_or(0.0),
        v.get(2).copied().unwrap_or(0.0),
        v.get(3).copied().unwrap_or(1.0),
    ]
}

fn add_mesh(build: &mut GltfBuild, mesh_index: i32, world: Mat4) {
    if mesh_index < 0 || mesh_index as usize >= build.meshes.len() {
        return;
    }
    let Some(gltf_mesh) = build.meshes[mesh_index as usize].as_object() else {
        return;
    };
    let primitives = as_slice(gltf_mesh.get("primitives"));
    for prim_obj in primitives {
        let Some(prim) = prim_obj.as_object() else {
            continue;
        };
        let Some(attributes) = prim.get("attributes").and_then(|v| v.as_object()) else {
            continue;
        };
        if !attributes.contains_key("POSITION") {
            continue;
        }
        let pos_acc = get_int_obj(attributes, "POSITION", 0);
        let verts = match read_vec_accessor(
            &build.accessors,
            &build.buffer_views,
            &build.buffers,
            pos_acc,
            3,
        ) {
            Some(v) if v.len() >= 9 => v,
            _ => continue,
        };
        build.mesh_count += 1;
        let nrm = if attributes.contains_key("NORMAL") {
            read_vec_accessor(
                &build.accessors,
                &build.buffer_views,
                &build.buffers,
                get_int_obj(attributes, "NORMAL", 0),
                3,
            )
        } else {
            None
        };
        let uv = if attributes.contains_key("TEXCOORD_0") {
            read_vec_accessor(
                &build.accessors,
                &build.buffer_views,
                &build.buffers,
                get_int_obj(attributes, "TEXCOORD_0", 0),
                2,
            )
        } else {
            None
        };
        let vertex_offset = (build.positions.len() / 3) as i32;
        let vertex_count = verts.len() / 3;
        build.positions.reserve(verts.len());
        build.normals.reserve(verts.len());
        build.uvs.reserve(vertex_count * 2);
        let identity = world.is_identity();
        if identity {
            build.positions.extend_from_slice(&verts);
            if let Some(ref nrm) = nrm {
                if nrm.len() >= verts.len() {
                    build.normals.extend_from_slice(&nrm[..verts.len()]);
                } else {
                    build.normals.extend_from_slice(nrm);
                    build.normals.resize(build.positions.len(), 0.0);
                }
            } else {
                build
                    .normals
                    .extend(std::iter::repeat(0.0).take(verts.len()));
            }
            if let Some(ref uv) = uv {
                let uv_len = vertex_count * 2;
                if uv.len() >= uv_len {
                    build.uvs.extend_from_slice(&uv[..uv_len]);
                } else {
                    build.uvs.extend_from_slice(uv);
                    build.uvs.resize(build.positions.len() / 3 * 2, 0.0);
                }
            } else {
                build
                    .uvs
                    .extend(std::iter::repeat(0.0).take(vertex_count * 2));
            }
        } else {
            for i in 0..vertex_count {
                let p = i * 3;
                let (x, y, z) = world.transform(verts[p], verts[p + 1], verts[p + 2]);
                build.positions.push(x);
                build.positions.push(y);
                build.positions.push(z);
                if let Some(ref nrm) = nrm {
                    if p + 2 < nrm.len() {
                        let (mut nx, mut ny, mut nz) =
                            world.transform_normal(nrm[p], nrm[p + 1], nrm[p + 2]);
                        let len = (nx * nx + ny * ny + nz * nz).sqrt();
                        if len > 1e-8 {
                            nx /= len;
                            ny /= len;
                            nz /= len;
                        }
                        build.normals.push(nx);
                        build.normals.push(ny);
                        build.normals.push(nz);
                    } else {
                        build.normals.extend_from_slice(&[0.0, 0.0, 0.0]);
                    }
                } else {
                    build.normals.extend_from_slice(&[0.0, 0.0, 0.0]);
                }
                if let Some(ref uv) = uv {
                    if i * 2 + 1 < uv.len() {
                        build.uvs.push(uv[i * 2]);
                        build.uvs.push(uv[i * 2 + 1]);
                    } else {
                        build.uvs.extend_from_slice(&[0.0, 0.0]);
                    }
                } else {
                    build.uvs.extend_from_slice(&[0.0, 0.0]);
                }
            }
        }
        let index_start = build.indices.len() as i32;
        let mode = get_int_obj(prim, "mode", 4);
        let src = if prim.contains_key("indices") {
            read_indices(
                &build.accessors,
                &build.buffer_views,
                &build.buffers,
                get_int_obj(prim, "indices", 0),
            )
        } else {
            None
        };
        let flip = world.determinant3x3() < 0.0;
        append_primitive_indices(
            &mut build.indices,
            src.as_deref(),
            vertex_offset,
            vertex_count as i32,
            mode,
            flip,
        );
        let mut part = MeshPart::new(index_start, build.indices.len() as i32 - index_start);
        apply_gltf_material(build, prim, &mut part);
        build.parts.push(part);
    }
}

fn apply_gltf_material(build: &mut GltfBuild, prim: &Map<String, Value>, part: &mut MeshPart) {
    if !prim.contains_key("material") {
        return;
    }
    let mat_index = get_int_obj(prim, "material", 0);
    let Some(mat) = build
        .materials
        .get(mat_index as usize)
        .and_then(|v| v.as_object())
    else {
        return;
    };
    let Some(pbr) = mat.get("pbrMetallicRoughness").and_then(|v| v.as_object()) else {
        return;
    };
    if let Some(factor) = as_float_array(pbr.get("baseColorFactor")) {
        if factor.len() >= 3 {
            part.color_r = factor[0];
            part.color_g = factor[1];
            part.color_b = factor[2];
            if factor.len() >= 4 {
                part.color_a = factor[3];
            }
        }
    }
    if let Some(tex_info) = pbr.get("baseColorTexture").and_then(|v| v.as_object()) {
        part.texture_index = resolve_gltf_texture(build, get_int_obj(tex_info, "index", -1));
    }
}

fn resolve_gltf_texture(build: &mut GltfBuild, texture_index: i32) -> i32 {
    if texture_index < 0 || texture_index as usize >= build.textures.len() {
        return -1;
    }
    let Some(texture) = build.textures[texture_index as usize].as_object() else {
        return -1;
    };
    if !texture.contains_key("source") {
        return -1;
    }
    let image_index = get_int_obj(texture, "source", 0);
    if image_index < 0 || image_index as usize >= build.images.len() {
        return -1;
    }
    build.needed_images.insert(image_index);
    image_index
}

fn finalize_gltf_textures(build: &mut GltfBuild) {
    if build.needed_images.is_empty() {
        return;
    }
    let mut jobs = Vec::with_capacity(build.needed_images.len());
    for &image_index in &build.needed_images {
        let Some(image) = build
            .images
            .get(image_index as usize)
            .and_then(|v| v.as_object())
        else {
            continue;
        };
        if let Some(bytes) =
            get_gltf_image_bytes(image, build.buffer_views, &build.buffers, &build.base_dir)
        {
            jobs.push((image_index, bytes));
        }
    }
    let decoded = decode_textures_parallel(jobs);
    let mut image_to_tex = HashMap::with_capacity(decoded.len());
    for (image_index, tex) in decoded {
        let slot = build.loaded.len() as i32;
        build.loaded.push(tex);
        image_to_tex.insert(image_index, slot);
    }
    for part in &mut build.parts {
        if part.texture_index >= 0 {
            part.texture_index = image_to_tex.get(&part.texture_index).copied().unwrap_or(-1);
        }
    }
}

fn decode_textures_parallel(jobs: Vec<(i32, Vec<u8>)>) -> Vec<(i32, MeshTexture)> {
    if jobs.is_empty() {
        return Vec::new();
    }
    if jobs.len() == 1 {
        return jobs
            .into_iter()
            .filter_map(|(id, bytes)| decode_texture(Some(&bytes)).map(|tex| (id, tex)))
            .collect();
    }
    let chunk = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let mut out = Vec::with_capacity(jobs.len());
    for batch in jobs.chunks(chunk) {
        thread::scope(|s| {
            let handles: Vec<_> = batch
                .iter()
                .map(|(id, bytes)| {
                    let id = *id;
                    let bytes = bytes.as_slice();
                    s.spawn(move || (id, decode_texture(Some(bytes))))
                })
                .collect();
            for handle in handles {
                if let Ok((id, Some(tex))) = handle.join() {
                    out.push((id, tex));
                }
            }
        });
    }
    out
}

fn get_gltf_image_bytes(
    image: &Map<String, Value>,
    buffer_views: &[Value],
    buffers: &[Cow<[u8]>],
    base_dir: &Path,
) -> Option<Vec<u8>> {
    if let Some(uri) = image.get("uri").and_then(|v| v.as_str()) {
        if !uri.is_empty() {
            if uri.len() >= 5 && uri[..5].eq_ignore_ascii_case("data:") {
                return decode_data_uri(uri);
            }
            let file_path = join_uri(Some(base_dir), uri);
            return fs::read(file_path).ok();
        }
    }
    if !image.contains_key("bufferView") {
        return None;
    }
    let view = buffer_views
        .get(get_int_obj(image, "bufferView", 0) as usize)?
        .as_object()?;
    let buffer_index = get_int_obj(view, "buffer", 0);
    if buffer_index < 0 || buffer_index as usize >= buffers.len() {
        return None;
    }
    let offset = get_int_obj(view, "byteOffset", 0) as usize;
    let length = get_int_obj(view, "byteLength", 0) as usize;
    let buffer = buffers[buffer_index as usize].as_ref();
    if length == 0 || offset + length > buffer.len() {
        return None;
    }
    Some(buffer[offset..offset + length].to_vec())
}

fn decode_texture(data: Option<&[u8]>) -> Option<MeshTexture> {
    let data = data?;
    if data.len() < 8 {
        return None;
    }
    match decode_texture_image(data) {
        Ok(tex) => Some(tex),
        Err(ex) => {
            log::write(&format!("Texture decode failed: {ex}"));
            None
        }
    }
}

fn decode_texture_image(data: &[u8]) -> Result<MeshTexture, String> {
    let img = image::load_from_memory(data)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    Ok(MeshTexture {
        width: w as i32,
        height: h as i32,
        stride: (w * 4) as i32,
        rgba: img.into_raw(),
    })
}

fn append_primitive_indices(
    dest: &mut Vec<i32>,
    src: Option<&[i32]>,
    vertex_offset: i32,
    vertex_count: i32,
    mut mode: i32,
    flip: bool,
) {
    let owned: Vec<i32>;
    let src = if let Some(s) = src {
        if s.is_empty() {
            owned = (0..vertex_count).collect();
            if mode != 5 && mode != 6 {
                mode = 4;
            }
            owned.as_slice()
        } else {
            s
        }
    } else {
        owned = (0..vertex_count).collect();
        if mode != 5 && mode != 6 {
            mode = 4;
        }
        owned.as_slice()
    };
    if mode == 5 {
        let mut i = 0;
        while i + 2 < src.len() {
            let a = vertex_offset + src[i];
            let b = vertex_offset + src[i + 1];
            let c = vertex_offset + src[i + 2];
            let odd = (i & 1) != 0;
            if odd {
                push_tri(dest, a, c, b, flip);
            } else {
                push_tri(dest, a, b, c, flip);
            }
            i += 1;
        }
        return;
    }
    if mode == 6 {
        let mut i = 1;
        while i + 1 < src.len() {
            push_tri(
                dest,
                vertex_offset + src[0],
                vertex_offset + src[i],
                vertex_offset + src[i + 1],
                flip,
            );
            i += 1;
        }
        return;
    }
    let mut i = 0;
    while i + 2 < src.len() {
        push_tri(
            dest,
            vertex_offset + src[i],
            vertex_offset + src[i + 1],
            vertex_offset + src[i + 2],
            flip,
        );
        i += 3;
    }
}

fn push_tri(dest: &mut Vec<i32>, a: i32, b: i32, c: i32, flip: bool) {
    if flip {
        dest.push(a);
        dest.push(c);
        dest.push(b);
    } else {
        dest.push(a);
        dest.push(b);
        dest.push(c);
    }
}

fn read_vec_accessor(
    accessors: &[Value],
    buffer_views: &[Value],
    buffers: &[Cow<[u8]>],
    accessor_index: i32,
    components: i32,
) -> Option<Vec<f32>> {
    let acc = accessors.get(accessor_index as usize)?.as_object()?;
    let count = get_int_obj(acc, "count", 0);
    let component_type = get_int_obj(acc, "componentType", 0);
    if count <= 0 || components <= 0 {
        return None;
    }
    let packed = components * component_size(component_type);
    let slice = get_accessor_bytes(acc, buffer_views, buffers, packed)?;
    let stride = get_byte_stride(acc, buffer_views, packed).max(packed);
    let count_vals = (count * components) as usize;
    if component_type == 5126 && stride == packed {
        let nbytes = count_vals * 4;
        if slice.len() >= nbytes {
            let mut values = vec![0.0f32; count_vals];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    slice.as_ptr(),
                    values.as_mut_ptr() as *mut u8,
                    nbytes,
                );
            }
            return Some(values);
        }
    }
    let mut values = vec![0.0f32; count_vals];
    let normalized = get_bool(acc, "normalized");
    let elem = component_size(component_type);
    for i in 0..count {
        let o = (i * stride) as usize;
        if o + packed as usize > slice.len() {
            break;
        }
        for c in 0..components {
            values[(i * components + c) as usize] =
                read_component(slice, o + (c * elem) as usize, component_type, normalized);
        }
    }
    Some(values)
}

fn read_indices(
    accessors: &[Value],
    buffer_views: &[Value],
    buffers: &[Cow<[u8]>],
    accessor_index: i32,
) -> Option<Vec<i32>> {
    let acc = accessors.get(accessor_index as usize)?.as_object()?;
    let count = get_int_obj(acc, "count", 0);
    let component_type = get_int_obj(acc, "componentType", 0);
    if count <= 0 {
        return Some(Vec::new());
    }
    let elem_size = component_size(component_type);
    let slice = match get_accessor_bytes(acc, buffer_views, buffers, elem_size) {
        Some(s) => s,
        None => return Some(Vec::new()),
    };
    let stride = get_byte_stride(acc, buffer_views, elem_size).max(elem_size);
    let n = count as usize;
    if stride == elem_size && component_type == 5125 && slice.len() >= n * 4 {
        let mut values = vec![0i32; n];
        unsafe {
            std::ptr::copy_nonoverlapping(slice.as_ptr(), values.as_mut_ptr() as *mut u8, n * 4);
        }
        return Some(values);
    }
    let mut values = vec![0i32; n];
    for i in 0..n {
        let o = i * stride as usize;
        if o + elem_size as usize > slice.len() {
            break;
        }
        values[i] = match component_type {
            5121 => slice[o] as i32,
            5123 => u16_le(slice, o) as i32,
            5125 => u32_le(slice, o) as i32,
            _ => i32_le(slice, o),
        };
    }
    Some(values)
}

fn get_byte_stride(acc: &Map<String, Value>, buffer_views: &[Value], packed: i32) -> i32 {
    if !acc.contains_key("bufferView") {
        return packed;
    }
    let Some(view) = buffer_views
        .get(get_int_obj(acc, "bufferView", 0) as usize)
        .and_then(|v| v.as_object())
    else {
        return packed;
    };
    let stride = get_int_obj(view, "byteStride", 0);
    if stride > 0 {
        stride
    } else {
        packed
    }
}

fn get_accessor_bytes<'b>(
    acc: &Map<String, Value>,
    buffer_views: &[Value],
    buffers: &'b [Cow<[u8]>],
    packed_size: i32,
) -> Option<&'b [u8]> {
    if !acc.contains_key("bufferView") {
        return None;
    }
    let view = buffer_views
        .get(get_int_obj(acc, "bufferView", 0) as usize)?
        .as_object()?;
    let buffer_index = get_int_obj(view, "buffer", 0);
    if buffer_index < 0 || buffer_index as usize >= buffers.len() {
        return None;
    }
    let buffer = buffers[buffer_index as usize].as_ref();
    let start = (get_int_obj(view, "byteOffset", 0) + get_int_obj(acc, "byteOffset", 0)) as i32;
    if start < 0 || start as usize >= buffer.len() {
        return None;
    }
    let count = get_int_obj(acc, "count", 0);
    let mut stride = get_int_obj(view, "byteStride", 0);
    if stride < packed_size {
        stride = packed_size;
    }
    let needed = start + stride * (count - 1).max(0) + packed_size;
    let length = ((needed - start).max(packed_size) as usize).min(buffer.len() - start as usize);
    Some(&buffer[start as usize..start as usize + length])
}

fn read_component(data: &[u8], offset: usize, component_type: i32, normalized: bool) -> f32 {
    match component_type {
        5126 => f32_le(data, offset),
        5121 => {
            let v = data[offset] as f32;
            if normalized {
                v / 255.0
            } else {
                v
            }
        }
        5120 => {
            let v = data[offset] as i8;
            if normalized {
                (v as f32 / 127.0).max(-1.0)
            } else {
                v as f32
            }
        }
        5123 => {
            let v = u16_le(data, offset) as f32;
            if normalized {
                v / 65535.0
            } else {
                v
            }
        }
        5122 => {
            let v = i16_le(data, offset);
            if normalized {
                (v as f32 / 32767.0).max(-1.0)
            } else {
                v as f32
            }
        }
        _ => f32_le(data, offset),
    }
}

fn as_slice(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Array(a)) => a.as_slice(),
        _ => &[],
    }
}

fn get_int_obj(dict: &Map<String, Value>, key: &str, fallback: i32) -> i32 {
    match dict.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| u as i64))
            .or_else(|| n.as_f64().map(|f| f as i64))
            .map(|i| i as i32)
            .unwrap_or(fallback),
        Some(Value::Bool(b)) => {
            if *b {
                1
            } else {
                0
            }
        }
        _ => fallback,
    }
}

fn get_bool(dict: &Map<String, Value>, key: &str) -> bool {
    match dict.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn as_float_array(v: Option<&Value>) -> Option<Vec<f32>> {
    let arr = v?.as_array()?;
    let mut values = Vec::with_capacity(arr.len());
    for item in arr {
        values.push(item.as_f64().unwrap_or(0.0) as f32);
    }
    Some(values)
}

fn as_int_list(v: Option<&Value>) -> Vec<i32> {
    let Some(arr) = v.and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .map(|item| {
            item.as_i64()
                .or_else(|| item.as_u64().map(|u| u as i64))
                .unwrap_or(0) as i32
        })
        .collect()
}

fn component_size(component_type: i32) -> i32 {
    match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        _ => 4,
    }
}

fn join_uri(base: Option<&Path>, uri: &str) -> PathBuf {
    let rel = uri.replace('/', std::path::MAIN_SEPARATOR_STR);
    match base {
        Some(b) => b.join(rel),
        None => PathBuf::from(rel),
    }
}

fn decode_data_uri(uri: &str) -> Option<Vec<u8>> {
    let comma = uri.find(',')?;
    decode_base64(&uri[comma + 1..])
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3 + 3);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            break;
        }
        let a = val(bytes[i])?;
        let b = if i + 1 < bytes.len() && bytes[i + 1] != b'=' {
            val(bytes[i + 1])?
        } else {
            0
        };
        let c = if i + 2 < bytes.len() && bytes[i + 2] != b'=' {
            val(bytes[i + 2])?
        } else {
            0
        };
        let d = if i + 3 < bytes.len() && bytes[i + 3] != b'=' {
            val(bytes[i + 3])?
        } else {
            0
        };
        output.push((a << 2) | (b >> 4));
        if i + 2 < bytes.len() && bytes[i + 2] != b'=' {
            output.push((b << 4) | (c >> 2));
        }
        if i + 3 < bytes.len() && bytes[i + 3] != b'=' {
            output.push((c << 6) | d);
        }
        i += 4;
    }
    Some(output)
}

fn load_obj(path: &str, mesh: &mut MeshData) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut positions = Vec::new();
    let mut texcoords = Vec::new();
    let mut out_pos = Vec::new();
    let mut out_uv = Vec::new();
    let mut indices = Vec::new();
    let mut parts = Vec::new();
    let mut materials: HashMap<String, ObjMtl> = HashMap::new();
    let mut current_mtl = String::new();
    let mut part_start = 0i32;
    let mut objects = 0i32;
    let mut groups = 0i32;
    let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new(""));

    let flush_part = |indices: &Vec<i32>,
                      parts: &mut Vec<MeshPart>,
                      part_start: &mut i32,
                      current_mtl: &str,
                      materials: &HashMap<String, ObjMtl>| {
        let count = indices.len() as i32 - *part_start;
        if count <= 0 {
            return;
        }
        let mut part = MeshPart::new(*part_start, count);
        if let Some(mtl) = materials.get(current_mtl) {
            part.color_r = mtl.r;
            part.color_g = mtl.g;
            part.color_b = mtl.b;
            part.texture_index = mtl.texture_index;
        }
        parts.push(part);
        *part_start = indices.len() as i32;
    };

    for raw in reader.lines() {
        let Ok(raw) = raw else { continue };
        let line = raw.trim();
        if line.len() < 2 || line.as_bytes()[0] == b'#' {
            continue;
        }
        if line.starts_with("o ") {
            objects += 1;
        } else if line.starts_with("g ") {
            groups += 1;
        } else if line.starts_with("mtllib ") {
            let mtl_path = base_dir.join(line[7..].trim());
            load_mtl(&mtl_path, &mut materials, &mut mesh.textures);
        } else if line.starts_with("usemtl ") {
            flush_part(
                &indices,
                &mut parts,
                &mut part_start,
                &current_mtl,
                &materials,
            );
            current_mtl = line[7..].trim().to_string();
        } else if line.starts_with("v ") {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 4 {
                continue;
            }
            positions.push(parse_float(p[1]));
            positions.push(parse_float(p[2]));
            positions.push(parse_float(p[3]));
        } else if line.starts_with("vt ") {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 3 {
                continue;
            }
            texcoords.push(parse_float(p[1]));
            texcoords.push(parse_float(p[2]));
        } else if line.starts_with("f ") {
            let p: Vec<&str> = line.split_whitespace().collect();
            let mut face = Vec::with_capacity(p.len().saturating_sub(1));
            let pos_count = (positions.len() / 3) as i32;
            let uv_count = (texcoords.len() / 2) as i32;
            for token in p.iter().skip(1) {
                let bits: Vec<&str> = token.split('/').collect();
                let Ok(mut pi) = bits[0].parse::<i32>() else {
                    continue;
                };
                if pi < 0 {
                    pi = pos_count + pi + 1;
                }
                pi -= 1;
                let mut ti = -1i32;
                if bits.len() > 1 && !bits[1].is_empty() {
                    if let Ok(parsed_ti) = bits[1].parse::<i32>() {
                        ti = if parsed_ti < 0 {
                            uv_count + parsed_ti + 1
                        } else {
                            parsed_ti
                        };
                        ti -= 1;
                    }
                }
                let vi = (out_pos.len() / 3) as i32;
                if (pi as u32).saturating_mul(3).saturating_add(2) < positions.len() as u32 {
                    let o = pi as usize * 3;
                    out_pos.push(positions[o]);
                    out_pos.push(positions[o + 1]);
                    out_pos.push(positions[o + 2]);
                } else {
                    out_pos.extend_from_slice(&[0.0, 0.0, 0.0]);
                }
                if ti >= 0 && (ti as usize) * 2 + 1 < texcoords.len() {
                    let o = ti as usize * 2;
                    out_uv.push(texcoords[o]);
                    out_uv.push(texcoords[o + 1]);
                } else {
                    out_uv.extend_from_slice(&[0.0, 0.0]);
                }
                face.push(vi);
            }
            let mut i = 1;
            while i + 1 < face.len() {
                indices.push(face[0]);
                indices.push(face[i]);
                indices.push(face[i + 1]);
                i += 1;
            }
        }
    }
    flush_part(
        &indices,
        &mut parts,
        &mut part_start,
        &current_mtl,
        &materials,
    );
    mesh.positions = if out_pos.is_empty() {
        positions
    } else {
        out_pos
    };
    mesh.indices = indices;
    mesh.tex_coords = out_uv;
    mesh.mesh_count = 1.max(if objects > 0 { objects } else { groups });
    mesh.parts = parts;
    Ok(())
}

struct ObjMtl {
    r: f32,
    g: f32,
    b: f32,
    texture_index: i32,
}

fn load_mtl(path: &Path, materials: &mut HashMap<String, ObjMtl>, textures: &mut Vec<MeshTexture>) {
    let Ok(file) = fs::File::open(path) else {
        return;
    };
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    let reader = BufReader::new(file);
    let mut current_name: Option<String> = None;
    for raw in reader.lines() {
        let Ok(raw) = raw else { continue };
        let line = raw.trim();
        if line.len() < 2 || line.as_bytes()[0] == b'#' {
            continue;
        }
        if line.len() >= 7 && line[..7].eq_ignore_ascii_case("newmtl ") {
            let name = line[7..].trim().to_string();
            materials.insert(
                name.clone(),
                ObjMtl {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    texture_index: -1,
                },
            );
            current_name = Some(name);
        } else if current_name.is_none() {
            continue;
        } else if line.len() >= 3 && line[..3].eq_ignore_ascii_case("Kd ") {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() >= 4 {
                if let Some(cur) = current_name.as_ref().and_then(|n| materials.get_mut(n)) {
                    cur.r = parse_float(p[1]);
                    cur.g = parse_float(p[2]);
                    cur.b = parse_float(p[3]);
                }
            }
        } else if line.len() >= 7 && line[..7].eq_ignore_ascii_case("map_Kd ") {
            let mut file_name = line[7..].trim().trim_matches('"').to_string();
            if let Some(sp) = file_name.rfind(' ') {
                if file_name.find('.').map(|d| d > sp).unwrap_or(false) {
                    file_name = file_name[sp + 1..].to_string();
                }
            }
            let tex_path = dir.join(file_name.replace('/', std::path::MAIN_SEPARATOR_STR));
            if !tex_path.is_file() {
                continue;
            }
            let Ok(bytes) = fs::read(&tex_path) else {
                continue;
            };
            let Some(decoded) = decode_texture(Some(&bytes)) else {
                continue;
            };
            if let Some(cur) = current_name.as_ref().and_then(|n| materials.get_mut(n)) {
                cur.texture_index = textures.len() as i32;
                textures.push(decoded);
            }
        }
    }
}

fn load_stl(path: &str, mesh: &mut MeshData) -> Result<(), String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() >= 84 && !looks_like_ascii_stl(&data) {
        let tri_count = i32_le(&data, 80);
        let mut positions = Vec::with_capacity(tri_count as usize * 9);
        let mut indices = Vec::with_capacity(tri_count as usize * 3);
        let mut offset = 84usize;
        let mut vertex = 0i32;
        for _ in 0..tri_count {
            if offset + 50 > data.len() {
                break;
            }
            offset += 12;
            for _ in 0..3 {
                positions.push(f32_le(&data, offset));
                positions.push(f32_le(&data, offset + 4));
                positions.push(f32_le(&data, offset + 8));
                offset += 12;
                indices.push(vertex);
                vertex += 1;
            }
            offset += 2;
        }
        mesh.positions = positions;
        mesh.indices = indices;
        return Ok(());
    }
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut ascii_verts = Vec::new();
    let mut ascii_idx = Vec::new();
    let mut vi = 0i32;
    for raw in reader.lines() {
        let Ok(raw) = raw else { continue };
        let line = raw.trim();
        if line.len() < 7 || !line[..7].eq_ignore_ascii_case("vertex ") {
            continue;
        }
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 4 {
            continue;
        }
        ascii_verts.push(parse_float(p[1]));
        ascii_verts.push(parse_float(p[2]));
        ascii_verts.push(parse_float(p[3]));
        ascii_idx.push(vi);
        vi += 1;
    }
    mesh.positions = ascii_verts;
    mesh.indices = ascii_idx;
    Ok(())
}

fn looks_like_ascii_stl(data: &[u8]) -> bool {
    let n = data.len().min(80);
    let header = String::from_utf8_lossy(&data[..n]).to_ascii_lowercase();
    header.starts_with("solid") && !header.contains('\0')
}

fn load_ply(path: &str, mesh: &mut MeshData) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0
        || !line.trim_start().starts_with("ply")
    {
        return Err("Not a PLY file".into());
    }
    let mut ascii = false;
    let mut vertex_count = 0i32;
    let mut face_count = 0i32;
    let mut props: Vec<String> = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.len() >= 12 && trimmed[..12].eq_ignore_ascii_case("format ascii") {
            ascii = true;
        } else if trimmed.len() >= 14 && trimmed[..14].eq_ignore_ascii_case("element vertex") {
            vertex_count = parse_trailing_int(trimmed);
        } else if trimmed.len() >= 12 && trimmed[..12].eq_ignore_ascii_case("element face") {
            face_count = parse_trailing_int(trimmed);
        } else if trimmed.len() >= 8
            && trimmed[..8].eq_ignore_ascii_case("property")
            && vertex_count > 0
            && face_count == 0
        {
            props.push(trimmed.to_string());
        } else if trimmed.eq_ignore_ascii_case("end_header") {
            break;
        }
    }
    if !ascii {
        mesh.error = Some("Binary PLY preview is not available yet".into());
        return Ok(());
    }
    let x_index = index_of_prop(&props, "x");
    let y_index = index_of_prop(&props, "y");
    let z_index = index_of_prop(&props, "z");
    if x_index < 0 || y_index < 0 || z_index < 0 {
        return Err("PLY missing x/y/z".into());
    }
    let mut positions = Vec::with_capacity(vertex_count as usize * 3);
    for _ in 0..vertex_count {
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let p: Vec<&str> = line.trim().split_whitespace().collect();
        if p.len() <= x_index.max(y_index).max(z_index) as usize {
            continue;
        }
        positions.push(parse_float(p[x_index as usize]));
        positions.push(parse_float(p[y_index as usize]));
        positions.push(parse_float(p[z_index as usize]));
    }
    let mut indices = Vec::with_capacity(face_count as usize * 3);
    for _ in 0..face_count {
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let p: Vec<&str> = line.trim().split_whitespace().collect();
        if p.len() < 4 {
            continue;
        }
        let Ok(n) = p[0].parse::<i32>() else { continue };
        if n < 3 || p.len() < n as usize + 1 {
            continue;
        }
        let Ok(i0) = p[1].parse::<i32>() else {
            continue;
        };
        let mut k = 1;
        while k + 1 < n {
            let Ok(a) = p[(k + 1) as usize].parse::<i32>() else {
                break;
            };
            let Ok(b) = p[(k + 2) as usize].parse::<i32>() else {
                break;
            };
            indices.push(i0);
            indices.push(a);
            indices.push(b);
            k += 1;
        }
    }
    mesh.positions = positions;
    mesh.indices = indices;
    Ok(())
}

fn index_of_prop(props: &[String], name: &str) -> i32 {
    for (i, p) in props.iter().enumerate() {
        let parts: Vec<&str> = p.split_whitespace().collect();
        if parts.len() >= 3 && parts[parts.len() - 1] == name {
            return i as i32;
        }
    }
    -1
}

fn parse_trailing_int(line: &str) -> i32 {
    line.split_whitespace()
        .last()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn parse_float(s: &str) -> f32 {
    s.parse().unwrap_or(0.0)
}

fn u32_le(data: &[u8], offset: usize) -> u32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&data[offset..offset + 4]);
    u32::from_le_bytes(b)
}
fn i32_le(data: &[u8], offset: usize) -> i32 {
    u32_le(data, offset) as i32
}
fn u16_le(data: &[u8], offset: usize) -> u16 {
    let mut b = [0u8; 2];
    b.copy_from_slice(&data[offset..offset + 2]);
    u16::from_le_bytes(b)
}
fn i16_le(data: &[u8], offset: usize) -> i16 {
    u16_le(data, offset) as i16
}
fn f32_le(data: &[u8], offset: usize) -> f32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&data[offset..offset + 4]);
    f32::from_le_bytes(b)
}
