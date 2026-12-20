struct Uniforms {
    scene_size: vec2<f32>,
    out_size: vec2<f32>,
    // x = saturation, y = brightness, z = smooth_upscale (0 nearest, 1 bilinear colors), w = aspect_mode (0 cover, 1 contain)
    grade_sat_bri_mode_aspect: vec4<f32>,
    // xyz = tint, w = unused
    grade_tint: vec4<f32>,
};

@group(0) @binding(0) var idx_tex: texture_2d<u32>;
@group(0) @binding(1) var pal_tex: texture_2d<f32>;
@group(0) @binding(2) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    // Top-left origin UV matching image row order.
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn sample_idx(p: vec2<i32>) -> vec3<f32> {
    let max_p = vec2<i32>(max(i32(u.scene_size.x) - 1, 0), max(i32(u.scene_size.y) - 1, 0));
    let cp = clamp(p, vec2<i32>(0, 0), max_p);
    let idx = i32(textureLoad(idx_tex, cp, 0).r);
    return textureLoad(pal_tex, vec2<i32>(idx, 0), 0).rgb;
}

fn apply_grade(c_in: vec3<f32>) -> vec3<f32> {
    let sat = u.grade_sat_bri_mode_aspect.x;
    let bri = u.grade_sat_bri_mode_aspect.y;
    let tint = u.grade_tint.xyz;
    let luma = dot(c_in, vec3<f32>(0.299, 0.587, 0.114));
    let c = (vec3<f32>(luma) + (c_in - vec3<f32>(luma)) * sat) * tint * bri;
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let scene_aspect = u.scene_size.x / max(u.scene_size.y, 1.0);
    let out_aspect = u.out_size.x / max(u.out_size.y, 1.0);
    let contain = u.grade_sat_bri_mode_aspect.w > 0.5;

    var scale = vec2<f32>(1.0, 1.0);
    if contain {
        if out_aspect > scene_aspect {
            scale.x = out_aspect / scene_aspect;
        } else {
            scale.y = scene_aspect / out_aspect;
        }
    } else {
        // cover: fill and crop
        if out_aspect > scene_aspect {
            scale.y = scene_aspect / out_aspect;
        } else {
            scale.x = out_aspect / scene_aspect;
        }
    }

    let uv = (in.uv - vec2<f32>(0.5)) * scale + vec2<f32>(0.5);
    if uv.x < 0.0 || uv.x >= 1.0 || uv.y < 0.0 || uv.y >= 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    var rgb: vec3<f32>;
    if u.grade_sat_bri_mode_aspect.z > 0.5 {
        // Smooth upscale: look up 4 neighboring palette colors and blend RGB, never indices.
        let f = uv * u.scene_size - vec2<f32>(0.5);
        let p0 = vec2<i32>(floor(f));
        let t = fract(f);
        let c00 = sample_idx(p0);
        let c10 = sample_idx(p0 + vec2<i32>(1, 0));
        let c01 = sample_idx(p0 + vec2<i32>(0, 1));
        let c11 = sample_idx(p0 + vec2<i32>(1, 1));
        rgb = mix(mix(c00, c10, t.x), mix(c01, c11, t.x), t.y);
    } else {
        rgb = sample_idx(vec2<i32>(floor(uv * u.scene_size)));
    }

    return vec4<f32>(apply_grade(rgb), 1.0);
}
