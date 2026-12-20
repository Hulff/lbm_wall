struct Uniforms {
    scene_size: vec2<f32>,
    out_size: vec2<f32>,
    // x = dst_x, y = dst_y, z = dst_w, w = dst_h (in output pixels)
    dst_rect: vec4<f32>,
    // x = saturation, y = brightness, z = filter (0 nearest, 1 sharp-bilinear, 2 smooth), w = fill (0 black, 1 blur)
    grade_sat_bri_filter_fill: vec4<f32>,
    // xyz = tint, w = unused
    grade_tint: vec4<f32>,
    // x = anim_t (seconds), y = rain_strength (0..1), zw = unused
    time_and_rain: vec4<f32>,
};

@group(0) @binding(0) var idx_tex: texture_2d<u32>;
@group(0) @binding(1) var pal_tex: texture_2d<f32>;
@group(0) @binding(2) var<uniform> u: Uniforms;
@group(0) @binding(3) var blur_tex: texture_2d<f32>;
@group(0) @binding(4) var blur_sampler: sampler;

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
    let sat = u.grade_sat_bri_filter_fill.x;
    let bri = u.grade_sat_bri_filter_fill.y;
    let tint = u.grade_tint.xyz;
    let luma = dot(c_in, vec3<f32>(0.299, 0.587, 0.114));
    let c = (vec3<f32>(luma) + (c_in - vec3<f32>(luma)) * sat) * tint * bri;
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn rain_layer(px: vec2<f32>, t: f32, scale: f32, speed: f32, seed: f32) -> f32 {
    let p = vec2<f32>(px.x + px.y * 0.18, px.y * 0.08 - t * speed) * scale;
    let cell = floor(p);
    let f = fract(p);
    let h = fract(sin(dot(cell + vec2<f32>(seed, seed * 1.7), vec2<f32>(127.1, 311.7))) * 43758.5453);
    let on = step(0.86, h);
    let x_mask = smoothstep(0.18, 0.0, abs(f.x - 0.5));
    let y_mask = smoothstep(0.0, 0.25, f.y) * smoothstep(1.0, 0.65, f.y);
    return on * x_mask * y_mask;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = in.uv * u.out_size;
    let uv = (px - u.dst_rect.xy) / max(u.dst_rect.zw, vec2<f32>(1.0));
    // Compute derivatives in uniform control flow before any early return.
    let f = uv * u.scene_size - vec2<f32>(0.5);
    let fw = max(fwidth(f), vec2<f32>(1e-5));

    if uv.x < 0.0 || uv.x >= 1.0 || uv.y < 0.0 || uv.y >= 1.0 {
        if u.grade_sat_bri_filter_fill.w > 0.5 {
            let scene_aspect = u.scene_size.x / max(u.scene_size.y, 1.0);
            let out_aspect = u.out_size.x / max(u.out_size.y, 1.0);
            var scale = vec2<f32>(1.0, 1.0);
            if out_aspect > scene_aspect {
                scale.y = scene_aspect / out_aspect;
            } else {
                scale.x = out_aspect / scene_aspect;
            }
            let cuv = (in.uv - vec2<f32>(0.5)) * scale + vec2<f32>(0.5);
            let b = textureSampleLevel(blur_tex, blur_sampler, cuv, 0.0).rgb;
            return vec4<f32>(apply_grade(b), 1.0);
        }
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    var rgb: vec3<f32>;
    let filter_mode = u.grade_sat_bri_filter_fill.z;
    if filter_mode < 0.5 {
        rgb = sample_idx(vec2<i32>(floor(uv * u.scene_size)));
    } else {
        let p0 = vec2<i32>(floor(f));
        let frac_f = fract(f);
        let t = select(
            frac_f,
            clamp((frac_f - vec2<f32>(0.5)) / fw + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0)),
            filter_mode < 1.5
        );
        let c00 = sample_idx(p0);
        let c10 = sample_idx(p0 + vec2<i32>(1, 0));
        let c01 = sample_idx(p0 + vec2<i32>(0, 1));
        let c11 = sample_idx(p0 + vec2<i32>(1, 1));
        rgb = mix(mix(c00, c10, t.x), mix(c01, c11, t.x), t.y);
    }

    var final_rgb = apply_grade(rgb);
    if u.time_and_rain.y > 0.001 {
        let t = u.time_and_rain.x;
        let r = (rain_layer(px, t, 0.14, 18.0, 1.0) * 0.65
            + rain_layer(px, t, 0.22, 26.0, 7.3) * 0.35)
            * u.time_and_rain.y;
        final_rgb = clamp(final_rgb + vec3<f32>(0.65, 0.78, 0.95) * (r * 0.22), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(final_rgb, 1.0);
}
