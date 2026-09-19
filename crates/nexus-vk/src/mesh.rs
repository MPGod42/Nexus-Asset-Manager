#[derive(Clone, Default)]
pub struct MeshPart {
    pub index_start: i32,
    pub index_count: i32,
    pub texture_index: i32,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
}

impl MeshPart {
    pub fn new(index_start: i32, index_count: i32) -> Self {
        Self {
            index_start,
            index_count,
            texture_index: -1,
            color_r: 1.0,
            color_g: 1.0,
            color_b: 1.0,
            color_a: 1.0,
        }
    }
}

#[derive(Clone, Default)]
pub struct MeshTexture {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct MeshData {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub indices: Vec<i32>,
    /// Interleaved GPU verts (centered). Filled on the load worker so the
    /// window thread only memcpy's into the vertex buffer.
    pub gpu_vertices: Vec<crate::types::Vertex>,
    pub gpu_indices: Vec<u32>,
    pub center_x: f32,
    pub center_y: f32,
    pub center_z: f32,
    pub radius: f32,
    pub min_x: f32,
    pub min_y: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub max_z: f32,
    pub label: String,
    pub error: Option<String>,
    pub mesh_count: i32,
    pub tex_coords: Vec<f32>,
    pub parts: Vec<MeshPart>,
    pub textures: Vec<MeshTexture>,
}

impl MeshData {
    pub fn with_label(label: impl Into<String>) -> Self {
        Self {
            radius: 1.0,
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn has_geometry(&self) -> bool {
        self.positions.len() >= 9 && (self.indices.len() >= 3 || self.positions.len() >= 9)
    }

    pub fn bounds_x(&self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }
    pub fn bounds_y(&self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }
    pub fn bounds_z(&self) -> f32 {
        (self.max_z - self.min_z).max(0.0)
    }

    pub fn compute_bounds(&mut self) {
        if self.positions.len() < 3 {
            self.radius = 1.0;
            return;
        }
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut min_z = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        let mut max_z = f32::MIN;
        let mut i = 0;
        while i + 2 < self.positions.len() {
            let x = self.positions[i];
            let y = self.positions[i + 1];
            let z = self.positions[i + 2];
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            min_z = min_z.min(z);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            max_z = max_z.max(z);
            i += 3;
        }
        self.min_x = min_x;
        self.min_y = min_y;
        self.min_z = min_z;
        self.max_x = max_x;
        self.max_y = max_y;
        self.max_z = max_z;
        self.center_x = (min_x + max_x) * 0.5;
        self.center_y = (min_y + max_y) * 0.5;
        self.center_z = (min_z + max_z) * 0.5;
        let dx = max_x - min_x;
        let dy = max_y - min_y;
        let dz = max_z - min_z;
        self.radius = (dx * dx + dy * dy + dz * dz).sqrt() * 0.5;
        if self.radius < 1e-6 {
            self.radius = 1.0;
        }
    }

    pub fn ensure_normals(&mut self) {
        let vert_floats = self.positions.len();
        if vert_floats < 9 {
            return;
        }
        if self.normals.len() == vert_floats {
            return;
        }
        let mut normals = vec![0.0f32; vert_floats];
        let vert_count = vert_floats / 3;
        let tri_count = self.indices.len() / 3;
        for t in 0..tri_count {
            let i0 = self.indices[t * 3];
            let i1 = self.indices[t * 3 + 1];
            let i2 = self.indices[t * 3 + 2];
            if (i0 as u32) >= vert_count as u32
                || (i1 as u32) >= vert_count as u32
                || (i2 as u32) >= vert_count as u32
            {
                continue;
            }
            let ax = self.positions[i0 as usize * 3];
            let ay = self.positions[i0 as usize * 3 + 1];
            let az = self.positions[i0 as usize * 3 + 2];
            let bx = self.positions[i1 as usize * 3];
            let by = self.positions[i1 as usize * 3 + 1];
            let bz = self.positions[i1 as usize * 3 + 2];
            let cx = self.positions[i2 as usize * 3];
            let cy = self.positions[i2 as usize * 3 + 1];
            let cz = self.positions[i2 as usize * 3 + 2];
            let e1x = bx - ax;
            let e1y = by - ay;
            let e1z = bz - az;
            let e2x = cx - ax;
            let e2y = cy - ay;
            let e2z = cz - az;
            let nx = e1y * e2z - e1z * e2y;
            let ny = e1z * e2x - e1x * e2z;
            let nz = e1x * e2y - e1y * e2x;
            add_oriented_normal(&mut normals, i0 as usize, nx, ny, nz);
            add_oriented_normal(&mut normals, i1 as usize, nx, ny, nz);
            add_oriented_normal(&mut normals, i2 as usize, nx, ny, nz);
        }
        for i in 0..vert_count {
            let nx = normals[i * 3];
            let ny = normals[i * 3 + 1];
            let nz = normals[i * 3 + 2];
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if len < 1e-8 {
                normals[i * 3 + 1] = 1.0;
                continue;
            }
            normals[i * 3] = nx / len;
            normals[i * 3 + 1] = ny / len;
            normals[i * 3 + 2] = nz / len;
        }
        self.normals = normals;
    }

    /// Build interleaved vertices / u32 indices on the loader thread.
    pub fn pack_for_gpu(&mut self) {
        let vert_count = self.vertex_count();
        if vert_count == 0 {
            self.gpu_vertices.clear();
            self.gpu_indices.clear();
            return;
        }
        let cx = self.center_x;
        let cy = self.center_y;
        let cz = self.center_z;
        let has_n = self.normals.len() == self.positions.len();
        let has_uv = self.tex_coords.len() >= vert_count * 2;
        let mut verts = vec![crate::types::Vertex::default(); vert_count];
        for i in 0..vert_count {
            verts[i].pos = [
                self.positions[i * 3] - cx,
                self.positions[i * 3 + 1] - cy,
                self.positions[i * 3 + 2] - cz,
            ];
            if has_n {
                verts[i].nrm = [
                    self.normals[i * 3],
                    self.normals[i * 3 + 1],
                    self.normals[i * 3 + 2],
                ];
            } else {
                verts[i].nrm = [0.0, 1.0, 0.0];
            }
            if has_uv {
                verts[i].uv = [self.tex_coords[i * 2], self.tex_coords[i * 2 + 1]];
            }
        }
        self.gpu_vertices = verts;
        if self.indices.is_empty() {
            self.gpu_indices = (0..vert_count as u32).collect();
        } else {
            self.gpu_indices = self.indices.iter().map(|&i| i as u32).collect();
        }
    }
}

fn add_oriented_normal(normals: &mut [f32], i: usize, mut nx: f32, mut ny: f32, mut nz: f32) {
    let o = i * 3;
    let ex = normals[o];
    let ey = normals[o + 1];
    let ez = normals[o + 2];
    if ex * nx + ey * ny + ez * nz < 0.0 && ex * ex + ey * ey + ez * ez > 1e-10 {
        nx = -nx;
        ny = -ny;
        nz = -nz;
    }
    normals[o] += nx;
    normals[o + 1] += ny;
    normals[o + 2] += nz;
}

#[derive(Clone, Copy, Default)]
pub struct Mat4 {
    pub m00: f32,
    pub m10: f32,
    pub m20: f32,
    pub m30: f32,
    pub m01: f32,
    pub m11: f32,
    pub m21: f32,
    pub m31: f32,
    pub m02: f32,
    pub m12: f32,
    pub m22: f32,
    pub m32: f32,
    pub m03: f32,
    pub m13: f32,
    pub m23: f32,
    pub m33: f32,
}

impl Mat4 {
    pub fn identity() -> Self {
        Self {
            m00: 1.0,
            m11: 1.0,
            m22: 1.0,
            m33: 1.0,
            ..Self::default()
        }
    }

    pub fn from_column_major(m: &[f32]) -> Self {
        Self {
            m00: m[0],
            m10: m[1],
            m20: m[2],
            m30: m[3],
            m01: m[4],
            m11: m[5],
            m21: m[6],
            m31: m[7],
            m02: m[8],
            m12: m[9],
            m22: m[10],
            m32: m[11],
            m03: m[12],
            m13: m[13],
            m23: m[14],
            m33: m[15],
        }
    }

    pub fn from_trs(t: &[f32], q: &[f32], s: &[f32]) -> Self {
        let x = q[0];
        let y = q[1];
        let z = q[2];
        let w = q[3];
        let xx = x * x;
        let yy = y * y;
        let zz = z * z;
        let xy = x * y;
        let xz = x * z;
        let yz = y * z;
        let wx = w * x;
        let wy = w * y;
        let wz = w * z;
        Self {
            m00: (1.0 - 2.0 * (yy + zz)) * s[0],
            m10: (2.0 * (xy + wz)) * s[0],
            m20: (2.0 * (xz - wy)) * s[0],
            m01: (2.0 * (xy - wz)) * s[1],
            m11: (1.0 - 2.0 * (xx + zz)) * s[1],
            m21: (2.0 * (yz + wx)) * s[1],
            m02: (2.0 * (xz + wy)) * s[2],
            m12: (2.0 * (yz - wx)) * s[2],
            m22: (1.0 - 2.0 * (xx + yy)) * s[2],
            m03: t[0],
            m13: t[1],
            m23: t[2],
            m33: 1.0,
            ..Self::default()
        }
    }

    pub fn multiply(self, b: Mat4) -> Mat4 {
        let a = self;
        Mat4 {
            m00: a.m00 * b.m00 + a.m01 * b.m10 + a.m02 * b.m20 + a.m03 * b.m30,
            m10: a.m10 * b.m00 + a.m11 * b.m10 + a.m12 * b.m20 + a.m13 * b.m30,
            m20: a.m20 * b.m00 + a.m21 * b.m10 + a.m22 * b.m20 + a.m23 * b.m30,
            m30: a.m30 * b.m00 + a.m31 * b.m10 + a.m32 * b.m20 + a.m33 * b.m30,
            m01: a.m00 * b.m01 + a.m01 * b.m11 + a.m02 * b.m21 + a.m03 * b.m31,
            m11: a.m10 * b.m01 + a.m11 * b.m11 + a.m12 * b.m21 + a.m13 * b.m31,
            m21: a.m20 * b.m01 + a.m21 * b.m11 + a.m22 * b.m21 + a.m23 * b.m31,
            m31: a.m30 * b.m01 + a.m31 * b.m11 + a.m32 * b.m21 + a.m33 * b.m31,
            m02: a.m00 * b.m02 + a.m01 * b.m12 + a.m02 * b.m22 + a.m03 * b.m32,
            m12: a.m10 * b.m02 + a.m11 * b.m12 + a.m12 * b.m22 + a.m13 * b.m32,
            m22: a.m20 * b.m02 + a.m21 * b.m12 + a.m22 * b.m22 + a.m23 * b.m32,
            m32: a.m30 * b.m02 + a.m31 * b.m12 + a.m32 * b.m22 + a.m33 * b.m32,
            m03: a.m00 * b.m03 + a.m01 * b.m13 + a.m02 * b.m23 + a.m03 * b.m33,
            m13: a.m10 * b.m03 + a.m11 * b.m13 + a.m12 * b.m23 + a.m13 * b.m33,
            m23: a.m20 * b.m03 + a.m21 * b.m13 + a.m22 * b.m23 + a.m23 * b.m33,
            m33: a.m30 * b.m03 + a.m31 * b.m13 + a.m32 * b.m23 + a.m33 * b.m33,
        }
    }

    pub fn transform(&self, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
        (
            self.m00 * x + self.m01 * y + self.m02 * z + self.m03,
            self.m10 * x + self.m11 * y + self.m12 * z + self.m13,
            self.m20 * x + self.m21 * y + self.m22 * z + self.m23,
        )
    }

    pub fn transform_normal(&self, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
        (
            self.m00 * x + self.m01 * y + self.m02 * z,
            self.m10 * x + self.m11 * y + self.m12 * z,
            self.m20 * x + self.m21 * y + self.m22 * z,
        )
    }

    pub fn determinant3x3(&self) -> f32 {
        self.m00 * (self.m11 * self.m22 - self.m12 * self.m21)
            - self.m01 * (self.m10 * self.m22 - self.m12 * self.m20)
            + self.m02 * (self.m10 * self.m21 - self.m11 * self.m20)
    }

    pub fn is_identity(self) -> bool {
        self.m00 == 1.0
            && self.m11 == 1.0
            && self.m22 == 1.0
            && self.m33 == 1.0
            && self.m10 == 0.0
            && self.m20 == 0.0
            && self.m30 == 0.0
            && self.m01 == 0.0
            && self.m21 == 0.0
            && self.m31 == 0.0
            && self.m02 == 0.0
            && self.m12 == 0.0
            && self.m32 == 0.0
            && self.m03 == 0.0
            && self.m13 == 0.0
            && self.m23 == 0.0
    }
}
