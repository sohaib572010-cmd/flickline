// Layer preparation: source sampling (YUV/RGBA), crop/flip/rotate90,
// chroma key, color adjustments, LUT, curves, HSL, wheels, mask.
// Output: premultiplied linear RGBA at clip resolution.
#include "common.wgsl"

struct Prep {
    src_size: vec2<f32>,
    dst_size: vec2<f32>,
    crop: vec4<f32>,
    kind: u32,
    rot90: u32,
    flip: u32,
    flags: u32,
    yuv_r: vec4<f32>,
    yuv_g: vec4<f32>,
    yuv_b: vec4<f32>,
    transfer: u32,
    taps: u32,
    _p0: u32,
    _p1: u32,
    chroma: vec4<f32>,
    chroma2: vec4<f32>,
    adj0: vec4<f32>,
    adj1: vec4<f32>,
    adj2: vec4<f32>,
    adj3: vec4<f32>,
    hsl: array<vec4<f32>, 8>,
    lift: vec4<f32>,
    gamma: vec4<f32>,
    gain: vec4<f32>,
    offset: vec4<f32>,
    mask0: vec4<f32>,
    mask1: vec4<f32>,
    mask2: vec4<u32>,
    misc: vec4<f32>,
};

@group(0) @binding(0) var tex_a: texture_2d<f32>;
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var tex_c: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var<uniform> u: Prep;
@group(0) @binding(5) var lut3d: texture_3d<f32>;
@group(0) @binding(6) var curves: texture_2d<f32>;

const F_CHROMA: u32 = 1u;
const F_ADJUST: u32 = 2u;
const F_LUT: u32 = 4u;
const F_MASK: u32 = 8u;
const F_CURVES: u32 = 16u;
const F_MATTE: u32 = 32u;
const F_HSL: u32 = 64u;
const F_WHEELS: u32 = 128u;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

// Maps output uv (display orientation) to source uv.
fn src_uv(uv0: vec2<f32>) -> vec2<f32> {
    var uv = uv0;
    switch u.rot90 {
        case 1u: { uv = vec2<f32>(uv.y, 1.0 - uv.x); }
        case 2u: { uv = vec2<f32>(1.0 - uv.x, 1.0 - uv.y); }
        case 3u: { uv = vec2<f32>(1.0 - uv.y, uv.x); }
        default: {}
    }
    if ((u.flip & 1u) != 0u) { uv.x = 1.0 - uv.x; }
    if ((u.flip & 2u) != 0u) { uv.y = 1.0 - uv.y; }
    return u.crop.xy + uv * u.crop.zw;
}

fn pq_eotf(e: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(max(e, vec3<f32>(0.0)), vec3<f32>(1.0 / m2));
    return pow(max(p - c1, vec3<f32>(0.0)) / (c2 - c3 * p), vec3<f32>(1.0 / m1)) * 10000.0;
}

// Simple luminance-preserving tone map from nits to SDR linear (BT.2390-like knee).
fn tonemap_nits(n: vec3<f32>) -> vec3<f32> {
    let x = n / 203.0;
    let l = luma(x);
    let lm = l / (1.0 + l / 4.0) * (1.0 + 1.0 / 16.0);
    return x * (lm / max(l, 1e-5));
}

fn hlg_inv(e: vec3<f32>) -> vec3<f32> {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    let lo = e * e / 3.0;
    let hi = (exp((e - c) / a) + b) / 12.0;
    return select(hi, lo, e <= vec3<f32>(0.5));
}

// Straight linear RGBA at source uv.
fn fetch(uv: vec2<f32>) -> vec4<f32> {
    if (u.kind == 0u) {
        let y = textureSampleLevel(tex_a, samp, uv, 0.0).r;
        let cb = textureSampleLevel(tex_b, samp, uv, 0.0).r;
        let cr = textureSampleLevel(tex_c, samp, uv, 0.0).r;
        let v = vec4<f32>(y, cb, cr, 1.0);
        let e = clamp(vec3<f32>(dot(u.yuv_r, v), dot(u.yuv_g, v), dot(u.yuv_b, v)), vec3<f32>(0.0), vec3<f32>(1.0));
        switch u.transfer {
            case 1u: { return vec4<f32>(tonemap_nits(pq_eotf(e)), 1.0); }
            case 2u: { return vec4<f32>(tonemap_nits(hlg_inv(e) * 1000.0), 1.0); }
            case 3u: { return vec4<f32>(e, 1.0); }
            default: { return vec4<f32>(srgb_to_linear(e), 1.0); }
        }
    }
    let c = textureSampleLevel(tex_a, samp, uv, 0.0);
    if (u.kind == 1u) {
        // premultiplied linear
        return unpremul(c);
    }
    // straight (texture view is *Srgb so values are already linear)
    return c;
}

fn fetch_aa(uv: vec2<f32>) -> vec4<f32> {
    if (u.taps <= 1u) { return fetch(uv); }
    // 4-tap supersample for large downscales.
    let d = 0.25 / u.dst_size * u.crop.zw;
    let a = fetch(uv + vec2<f32>(-d.x, -d.y));
    let b = fetch(uv + vec2<f32>(d.x, -d.y));
    let c = fetch(uv + vec2<f32>(-d.x, d.y));
    let e = fetch(uv + vec2<f32>(d.x, d.y));
    return (a + b + c + e) * 0.25;
}

fn ycbcr(c: vec3<f32>) -> vec2<f32> {
    let cb = -0.1146 * c.r - 0.3854 * c.g + 0.5 * c.b;
    let cr = 0.5 * c.r - 0.4542 * c.g - 0.0458 * c.b;
    return vec2<f32>(cb, cr);
}

fn hue_weight(h: f32, center: f32, width: f32) -> f32 {
    var d = abs(h - center);
    d = min(d, 1.0 - d);
    return 1.0 - smoothstep(0.0, width, d);
}

fn wheel_rgb(w: vec4<f32>) -> vec3<f32> {
    // x/y wheel offset -> rgb tint (zero-sum), plus luminance.
    let r = 0.6 * w.x;
    let b = 0.6 * (-0.5 * w.x - 0.866 * w.y);
    let g = 0.6 * (-0.5 * w.x + 0.866 * w.y);
    return vec3<f32>(r, g, b);
}

fn adjust(c0: vec3<f32>, uv: vec2<f32>, suv: vec2<f32>) -> vec3<f32> {
    var lin = c0;
    // White balance + exposure in linear light.
    let temp = u.adj0.x / 100.0;
    let tint = u.adj0.y / 100.0;
    lin = lin * vec3<f32>(1.0 + 0.25 * temp, 1.0 - 0.2 * tint, 1.0 - 0.25 * temp);
    lin = lin * exp2(u.adj0.w / 100.0 * 2.0);
    var c = linear_to_srgb(max(lin, vec3<f32>(0.0)));
    // Sharpen / clarity: unsharp mask from neighbor luma.
    let sharpen = u.adj2.z / 100.0;
    let clarity = u.adj2.w / 100.0;
    if (abs(sharpen) > 0.0 || abs(clarity) > 0.0) {
        let px = 1.0 / u.src_size * u.crop.zw;
        let l0 = luma(c);
        let n1 = luma(linear_to_srgb(fetch(suv + vec2<f32>(px.x, 0.0)).rgb));
        let n2 = luma(linear_to_srgb(fetch(suv - vec2<f32>(px.x, 0.0)).rgb));
        let n3 = luma(linear_to_srgb(fetch(suv + vec2<f32>(0.0, px.y)).rgb));
        let n4 = luma(linear_to_srgb(fetch(suv - vec2<f32>(0.0, px.y)).rgb));
        let detail = l0 - (n1 + n2 + n3 + n4) * 0.25;
        let px4 = px * 4.0;
        let m1 = luma(linear_to_srgb(fetch(suv + px4).rgb));
        let m2 = luma(linear_to_srgb(fetch(suv - px4).rgb));
        let mid = l0 - (m1 + m2) * 0.5;
        c = c + vec3<f32>(detail * sharpen * 2.0 + mid * clarity * 0.8 * (1.0 - abs(l0 - 0.5) * 2.0));
    }
    // Contrast around mid grey.
    c = (c - 0.5) * (1.0 + u.adj1.x / 100.0) + 0.5;
    let l = luma(c);
    // Highlights / shadows.
    c = c + vec3<f32>(u.adj1.y / 100.0 * 0.3 * smoothstep(0.45, 1.0, l));
    c = c + vec3<f32>(u.adj1.z / 100.0 * 0.3 * (1.0 - smoothstep(0.0, 0.55, l)));
    // Whites / blacks (levels).
    let wp = 1.0 - u.adj1.w / 100.0 * 0.25;
    let bp = -u.adj2.x / 100.0 * 0.15;
    c = (c - bp) / max(wp - bp, 0.05);
    // Brilliance: lift shadows, compress highlights.
    let br = u.adj2.y / 100.0;
    let l2 = luma(c);
    c = c + vec3<f32>(br * 0.2 * (1.0 - l2) * l2 * 2.0);
    // Saturation.
    let l3 = luma(c);
    c = mix(vec3<f32>(l3), c, 1.0 + u.adj0.z / 100.0);
    // Fade.
    let fade = u.adj3.y / 100.0;
    c = c * (1.0 - fade * 0.35) + vec3<f32>(fade * 0.18);
    // Vignette (negative darkens).
    let vig = u.adj3.x / 100.0;
    if (abs(vig) > 0.0) {
        let d = distance(uv, vec2<f32>(0.5));
        let w = smoothstep(0.25, 0.8, d);
        c = c * (1.0 + vig * w);
    }
    // Grain.
    let grain = u.adj3.z / 100.0;
    if (grain > 0.0) {
        let n = hash12(uv * u.dst_size + vec2<f32>(u.misc.x * 61.0, u.misc.y * 17.0)) - 0.5;
        c = c + vec3<f32>(n * grain * 0.25);
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn apply_hsl(c: vec3<f32>) -> vec3<f32> {
    var hsl = rgb2hsl(c);
    let centers = array<f32, 8>(0.0, 30.0 / 360.0, 60.0 / 360.0, 120.0 / 360.0, 180.0 / 360.0, 240.0 / 360.0, 275.0 / 360.0, 315.0 / 360.0);
    var dh = 0.0;
    var ds = 0.0;
    var dl = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        let w = hue_weight(hsl.x, centers[i], 0.09) * smoothstep(0.02, 0.2, hsl.y);
        dh = dh + w * u.hsl[i].x / 100.0 * (30.0 / 360.0);
        ds = ds + w * u.hsl[i].y / 100.0;
        dl = dl + w * u.hsl[i].z / 100.0;
    }
    hsl.x = fract(hsl.x + dh);
    hsl.y = clamp(hsl.y * (1.0 + ds), 0.0, 1.0);
    hsl.z = clamp(hsl.z + dl * 0.25 * hsl.y, 0.0, 1.0);
    return hsl2rgb(hsl);
}

fn mask_alpha(uv: vec2<f32>) -> f32 {
    let center = u.mask0.xy;
    // Size is in units of the layer's short side so circles stay round.
    let size = max(u.mask0.zw, vec2<f32>(1e-3)) * min(u.dst_size.x, u.dst_size.y);
    var q = (uv - 0.5 - center * 0.5) * u.dst_size;
    q = rot2(-u.mask1.x) * q;
    let feather = max(u.mask1.y / 100.0 * min(u.dst_size.x, u.dst_size.y) * 0.25, 1.0);
    var d = 0.0;
    switch u.mask2.x {
        case 0u: { d = q.y; }
        case 1u: { d = abs(q.y) - size.y * 0.5; }
        case 2u: { d = sd_ellipse(q, size * 0.5); }
        case 3u: {
            let r = u.mask1.z / 100.0 * min(size.x, size.y) * 0.5;
            d = sd_round_box(q, size * 0.5, r);
        }
        case 4u: {
            let s = min(size.x, size.y);
            d = sd_heart(q / s + vec2<f32>(0.0, 0.0)) * s;
        }
        default: {
            let s = min(size.x, size.y) * 0.5;
            d = sd_star5(q / s, 1.0, 0.45) * s;
        }
    }
    var a = 1.0 - smoothstep(-feather, feather, d);
    if (u.mask1.w > 0.5) { a = 1.0 - a; }
    return a;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let suv = src_uv(in.uv);
    var c = fetch_aa(suv);
    var alpha = c.a;
    var rgb = c.rgb;
    if ((u.flags & F_CHROMA) != 0u) {
        let disp = linear_to_srgb(rgb);
        let k = ycbcr(disp) - u.chroma.xy;
        let dist = length(k);
        let thr = u.chroma.z;
        let edge = max(u.chroma.w, 0.001);
        let ka = smoothstep(thr, thr + edge, dist);
        // Spill suppression: pull the key hue out near the edge.
        let spill = u.chroma2.y * (1.0 - ka);
        let l = luma(disp);
        var d2 = mix(disp, vec3<f32>(l), clamp(spill, 0.0, 1.0));
        // Shadow: keep dark areas of the key region partially opaque.
        let shadow = u.chroma2.x * (1.0 - ka) * (1.0 - smoothstep(0.0, 0.6, l));
        alpha = alpha * clamp(ka + shadow, 0.0, 1.0);
        if ((u.flags & F_MATTE) != 0u) {
            return vec4<f32>(vec3<f32>(alpha), 1.0);
        }
        rgb = srgb_to_linear(d2);
    }
    if ((u.flags & (F_ADJUST | F_LUT | F_CURVES | F_HSL | F_WHEELS)) != 0u) {
        var disp = linear_to_srgb(rgb);
        if ((u.flags & F_ADJUST) != 0u) {
            disp = adjust(rgb, in.uv, suv);
        }
        if ((u.flags & F_HSL) != 0u) {
            disp = apply_hsl(disp);
        }
        if ((u.flags & F_CURVES) != 0u) {
            let n = 255.0;
            let r = textureSampleLevel(curves, samp, vec2<f32>((disp.r * n + 0.5) / 256.0, 0.5), 0.0).r;
            let g = textureSampleLevel(curves, samp, vec2<f32>((disp.g * n + 0.5) / 256.0, 0.5), 0.0).g;
            let b = textureSampleLevel(curves, samp, vec2<f32>((disp.b * n + 0.5) / 256.0, 0.5), 0.0).b;
            var cc = vec3<f32>(r, g, b);
            let l0 = luma(cc);
            let l1 = textureSampleLevel(curves, samp, vec2<f32>((l0 * n + 0.5) / 256.0, 0.5), 0.0).a;
            cc = cc * (l1 / max(l0, 1e-4));
            disp = clamp(cc, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        if ((u.flags & F_WHEELS) != 0u) {
            let lift = wheel_rgb(u.lift) * 0.25 + vec3<f32>(u.lift.z * 0.2);
            let gain = vec3<f32>(1.0) + wheel_rgb(u.gain) * 0.5 + vec3<f32>(u.gain.z * 0.5);
            let gam = max(vec3<f32>(1.0) + wheel_rgb(u.gamma) * 0.5 + vec3<f32>(u.gamma.z * 0.5), vec3<f32>(0.1));
            let off = wheel_rgb(u.offset) * 0.15 + vec3<f32>(u.offset.z * 0.15);
            var cc = disp * gain + lift * (vec3<f32>(1.0) - disp);
            cc = pow(clamp(cc, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0) / gam) + off;
            disp = clamp(cc, vec3<f32>(0.0), vec3<f32>(1.0));
        }
        if ((u.flags & F_LUT) != 0u) {
            let dims = vec3<f32>(textureDimensions(lut3d));
            let coord = (clamp(disp, vec3<f32>(0.0), vec3<f32>(1.0)) * (dims - 1.0) + 0.5) / dims;
            let graded = textureSampleLevel(lut3d, samp, coord, 0.0).rgb;
            disp = mix(disp, graded, clamp(u.adj3.w, 0.0, 1.0));
        }
        rgb = srgb_to_linear(disp);
    }
    if ((u.flags & F_MASK) != 0u) {
        alpha = alpha * mask_alpha(in.uv);
    }
    return vec4<f32>(rgb * alpha, alpha);
}
