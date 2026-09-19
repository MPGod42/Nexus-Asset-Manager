#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Camera displacement in view-plane units, relative to the mesh radius.
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.65,
            pitch: 0.45,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

impl OrbitCamera {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.4, 1.4);
    }

    pub fn apply_zoom(&mut self, wheel_delta: i32) {
        self.zoom *= if wheel_delta > 0 { 1.12 } else { 0.89 };
        self.zoom = self.zoom.clamp(0.2, 8.0);
    }

    /// Move the camera parallel to the view plane.  The displacement is kept
    /// relative to mesh size so a drag feels consistent across model scales.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        const PAN_PER_PIXEL: f32 = 0.002;
        let scale = PAN_PER_PIXEL / self.zoom.max(0.15);
        // Match the usual DCC gesture: the model follows the right-drag.
        self.pan_x -= dx * scale;
        self.pan_y += dy * scale;
    }
}

#[derive(Clone, Copy, Default)]
pub struct Matrix {
    pub m: [f32; 16],
}

impl Matrix {
    pub fn identity() -> Self {
        let mut m = [0.0f32; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        Self { m }
    }

    pub fn mul(self, rhs: Self) -> Self {
        let mut r = [0.0f32; 16];
        for row in 0..4 {
            for col in 0..4 {
                r[row * 4 + col] = self.m[row * 4] * rhs.m[col]
                    + self.m[row * 4 + 1] * rhs.m[4 + col]
                    + self.m[row * 4 + 2] * rhs.m[8 + col]
                    + self.m[row * 4 + 3] * rhs.m[12 + col];
            }
        }
        Self { m: r }
    }

    pub fn rotation_y(angle: f32) -> Self {
        let c = angle.cos();
        let s = angle.sin();
        let mut m = Self::identity().m;
        m[0] = c;
        m[2] = s;
        m[8] = -s;
        m[10] = c;
        Self { m }
    }

    pub fn rotation_x(angle: f32) -> Self {
        let c = angle.cos();
        let s = angle.sin();
        let mut m = Self::identity().m;
        m[5] = c;
        m[6] = s;
        m[9] = -s;
        m[10] = c;
        Self { m }
    }

    pub fn look_at_lh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Self {
        let z = normalize([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        let x = normalize(cross(up, z));
        let y = cross(z, x);
        let mut m = Self::identity().m;
        m[0] = x[0];
        m[1] = y[0];
        m[2] = z[0];
        m[4] = x[1];
        m[5] = y[1];
        m[6] = z[1];
        m[8] = x[2];
        m[9] = y[2];
        m[10] = z[2];
        m[12] = -dot(x, eye);
        m[13] = -dot(y, eye);
        m[14] = -dot(z, eye);
        Self { m }
    }

    pub fn perspective_fov_lh(fov: f32, aspect: f32, znear: f32, zfar: f32) -> Self {
        let y_scale = 1.0 / (fov * 0.5).tan();
        let q = zfar / (zfar - znear);
        let mut m = [0.0f32; 16];
        m[0] = y_scale / aspect;
        m[5] = y_scale;
        m[10] = q;
        m[11] = 1.0;
        m[14] = -q * znear;
        Self { m }
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-12 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn camera_matrices(cam: OrbitCamera, radius: f32, aspect: f32) -> (Matrix, Matrix) {
    let radius = if radius > 1e-6 { radius } else { 1.0 };
    let dist = radius * 2.6 / cam.zoom.max(0.15);
    let znear = (radius * 0.01).max(0.01);
    let zfar = dist + radius * 10.0;
    let world = Matrix::rotation_y(-cam.yaw).mul(Matrix::rotation_x(-cam.pitch));
    let pan = [cam.pan_x * radius, cam.pan_y * radius, 0.0];
    let view = Matrix::look_at_lh([pan[0], pan[1], -dist], pan, [0.0, 1.0, 0.0]);
    let proj = Matrix::perspective_fov_lh(std::f32::consts::PI / 180.0 * 45.0, aspect, znear, zfar);
    let world_view = world.mul(view);
    let wvp = world_view.mul(proj);
    (wvp, world_view)
}
