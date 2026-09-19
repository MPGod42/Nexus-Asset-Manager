struct Matrices {
    world_view_proj: mat4x4<f32>,
    world_view: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> ubo: Matrices;
@group(0) @binding(1) var albedo_tex: texture_2d<f32>;
@group(0) @binding(2) var albedo_samp: sampler;

struct Push {
    mode: i32,
    lighting: i32,
    _p1: i32,
    _p2: i32,
    base_color: vec4<f32>,
}

var<push_constant> pc: Push;

struct VSIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct VSOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) view_n: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

fn sat(v: f32) -> f32 {
    return clamp(v, 0.0, 1.0);
}

@vertex
fn vs_main(input: VSIn) -> VSOut {
    var o: VSOut;
    o.pos = ubo.world_view_proj * vec4<f32>(input.pos, 1.0);
    if (pc.mode == 1) {
        o.view_n = input.nrm;
    } else {
        o.view_n = (ubo.world_view * vec4<f32>(input.nrm, 0.0)).xyz;
    }
    o.uv = input.uv;
    return o;
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    if (pc.mode == 1) {
        return vec4<f32>(input.view_n, 1.0);
    }
    var n = normalize(input.view_n);
    // front_facing is inverted vs Three.js/GL (Vulkan Y-down), so do not
    // flip normals here — that made the key light appear to come from below.
    if (pc.mode == 3) {
        return vec4<f32>(n * 0.5 + vec3<f32>(0.5, 0.5, 0.5), 1.0);
    }
    if (pc.mode == 2) {
        return vec4<f32>(0.22, 0.741, 0.973, 1.0);
    }

    var albedo: vec3<f32>;
    if (pc.mode == 4) {
        albedo = vec3<f32>(0.820, 0.835, 0.859);
    } else {
        albedo = textureSample(albedo_tex, albedo_samp, input.uv).rgb * pc.base_color.rgb;
    }

    if (pc.lighting == 3) {
        return vec4<f32>(albedo, 1.0);
    }

    var l_key = normalize(vec3<f32>(0.45, 0.82, -0.35));
    var l_fill = normalize(vec3<f32>(-0.55, 0.35, -0.25));
    var l_rim = normalize(vec3<f32>(0.05, 0.55, 0.82));
    var fill_col = vec3<f32>(1.0, 1.0, 1.0);
    var rim_col = vec3<f32>(0.85, 0.92, 1.0);
    var key_str = 0.95;
    var fill_str = 0.35;
    var rim_str = 0.16;
    var ambient = 0.22;

    if (pc.lighting == 1) {
        l_key = normalize(vec3<f32>(0.55, 0.35, -0.45));
        l_fill = normalize(vec3<f32>(-0.4, 0.25, 0.2));
        fill_col = vec3<f32>(0.35, 0.42, 0.72);
        rim_col = vec3<f32>(1.0, 0.55, 0.22);
        key_str = 1.15;
        fill_str = 0.45;
        ambient = 0.16;
    } else if (pc.lighting == 2) {
        l_key = normalize(vec3<f32>(0.7, 0.2, -0.2));
        l_fill = normalize(vec3<f32>(-0.7, 0.15, -0.15));
        fill_col = vec3<f32>(0.0, 0.94, 1.0);
        rim_col = vec3<f32>(1.0, 0.0, 0.5);
        key_str = 0.85;
        fill_str = 0.85;
        rim_str = 0.35;
        ambient = 0.08;
        albedo = albedo * vec3<f32>(0.85, 0.8, 1.0);
    }

    var lit = albedo * ambient;
    lit += albedo * sat(dot(n, l_key)) * key_str;
    lit += albedo * sat(dot(n, l_fill)) * fill_str * fill_col;
    lit += sat(dot(n, l_rim)) * rim_str * rim_col;
    if (pc.mode != 4) {
        let h = normalize(l_key + vec3<f32>(0.0, 0.0, -1.0));
        lit += pow(sat(dot(n, h)), 32.0) * 0.14;
    }
    return vec4<f32>(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
