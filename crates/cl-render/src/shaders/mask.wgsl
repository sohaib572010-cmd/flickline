// Where a layer shows: a stack of masks, a second picture as matte, or a
// processed picture mixed over the untouched one inside a mask.
#include "common.wgsl"

struct Shape {
    // center.xy (layer halves), size.xy (short sides)
    place: vec4<f32>,
    // rotation, feather, roundness, expand
    form: vec4<f32>,
    // shape, invert, mode, points from | count << 16
    info: vec4<u32>,
};

struct Masks {
    size: vec2<f32>,
    count: u32,
    // 0 = masks only, 1 = mix over `base`, 2..5 = `base` is a matte
    op: u32,
    shapes: array<Shape, 8>,
    points: array<vec4<f32>, 256>,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: Masks;
@group(0) @binding(3) var base: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

fn point_at(i: u32) -> vec2<f32> {
    let v = u.points[i / 2u];
    return select(v.zw, v.xy, (i & 1u) == 0u);
}

fn sd_path(p: vec2<f32>, from_: u32, n: u32) -> f32 {
    if (n < 3u) { return 1e6; }
    var d = 1e12;
    var s = 1.0;
    var a = point_at(from_ + n - 1u);
    for (var i = 0u; i < n; i = i + 1u) {
        let b = point_at(from_ + i);
        let e = a - b;
        let w = p - b;
        let q = w - e * clamp(dot(w, e) / max(dot(e, e), 1e-12), 0.0, 1.0);
        d = min(d, dot(q, q));
        let c = vec3<bool>((p.y >= b.y), (p.y < a.y), (e.x * w.y > e.y * w.x));
        if (all(c) || all(!c)) { s = -s; }
        a = b;
    }
    return s * sqrt(d);
}

fn mask_one(m: Shape, uv: vec2<f32>) -> f32 {
    let short = min(u.size.x, u.size.y);
    // Size is in units of the layer's short side so circles stay round.
    let size = max(m.place.zw, vec2<f32>(1e-3)) * short;
    var q = (uv - 0.5 - m.place.xy * 0.5) * u.size;
    q = rot2(-m.form.x) * q;
    let feather = max(m.form.y / 100.0 * short * 0.25, 1.0);
    var d = 0.0;
    switch m.info.x {
        case 0u: { d = q.y; }
        case 1u: { d = abs(q.y) - size.y * 0.5; }
        case 2u: { d = sd_ellipse(q, size * 0.5); }
        case 3u: {
            let r = m.form.z / 100.0 * min(size.x, size.y) * 0.5;
            d = sd_round_box(q, size * 0.5, r);
        }
        case 4u: {
            let s = min(size.x, size.y);
            d = sd_heart(q / s) * s;
        }
        case 5u: {
            let s = min(size.x, size.y) * 0.5;
            d = sd_star5(q / s, 1.0, 0.45) * s;
        }
        default: {
            d = sd_path(q / size, m.info.w & 0xffffu, m.info.w >> 16u) * min(size.x, size.y);
        }
    }
    d = d - m.form.w / 100.0 * short * 0.5;
    var a = 1.0 - smoothstep(-feather, feather, d);
    if (m.info.y != 0u) { a = 1.0 - a; }
    return a;
}

fn masks(uv: vec2<f32>) -> f32 {
    var a = 0.0;
    for (var i = 0u; i < u.count; i = i + 1u) {
        let m = mask_one(u.shapes[i], uv);
        let mode = u.shapes[i].info.z;
        // What the first mask takes away, it takes from the whole layer.
        if (i == 0u && mode != 0u) { a = 1.0; }
        switch mode {
            case 0u: { a = a + m - a * m; }
            case 1u: { a = a * (1.0 - m); }
            default: { a = a * m; }
        }
    }
    return a;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(tex, samp, in.uv, 0.0);
    if (u.op == 0u) { return c * masks(in.uv); }
    let b = textureSampleLevel(base, samp, in.uv, 0.0);
    switch u.op {
        case 1u: { return mix(b, c, masks(in.uv)); }
        case 2u: { return c * b.a; }
        case 3u: { return c * (1.0 - b.a); }
        case 4u: { return c * luma(linear_to_srgb(b.rgb)); }
        default: { return c * (1.0 - luma(linear_to_srgb(b.rgb))); }
    }
}
