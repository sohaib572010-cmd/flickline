// Output conversion compute shaders: premultiplied linear Rgba16Float ->
// packed RGBA8 (sRGB, straight) or I420 BT.709 limited range.
#include "common.wgsl"

struct Conv {
    width: u32,
    height: u32,
    y_stride: u32,
    c_stride: u32,
    u_offset: u32,
    v_offset: u32,
    bg: u32,
    _p: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> outbuf: array<u32>;
@group(0) @binding(2) var<uniform> cv: Conv;

fn load_display(x: u32, y: u32) -> vec3<f32> {
    let p = vec2<i32>(i32(min(x, cv.width - 1u)), i32(min(y, cv.height - 1u)));
    let c = textureLoad(src, p, 0);
    // Composite over black (opaque output).
    return linear_to_srgb(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
}

fn pack4(a: f32, b: f32, c: f32, d: f32) -> u32 {
    let q = vec4<u32>(round(clamp(vec4<f32>(a, b, c, d), vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
    return q.x | (q.y << 8u) | (q.z << 16u) | (q.w << 24u);
}

@compute @workgroup_size(16, 16)
fn to_rgba8(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= cv.width || id.y >= cv.height) { return; }
    let c = textureLoad(src, vec2<i32>(id.xy), 0);
    let u = unpremul(c);
    let s = linear_to_srgb(clamp(u.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    outbuf[id.y * cv.width + id.x] = pack4(s.r, s.g, s.b, u.a);
}

// Straight sRGB with 16 bits per channel, little endian (rgba64le).
@compute @workgroup_size(16, 16)
fn to_rgba16(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= cv.width || id.y >= cv.height) { return; }
    let u = unpremul(textureLoad(src, vec2<i32>(id.xy), 0));
    let s = linear_to_srgb(clamp(u.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    let q = vec4<u32>(round(clamp(vec4<f32>(s, u.a), vec4<f32>(0.0), vec4<f32>(1.0)) * 65535.0));
    let at = (id.y * cv.width + id.x) * 2u;
    outbuf[at] = q.x | (q.y << 16u);
    outbuf[at + 1u] = q.z | (q.w << 16u);
}

fn y_of(c: vec3<f32>) -> f32 {
    return (16.0 + 219.0 * dot(c, vec3<f32>(0.2126, 0.7152, 0.0722))) / 255.0;
}

// Each invocation converts an 8x2 pixel block.
@compute @workgroup_size(8, 8)
fn to_i420(@builtin(global_invocation_id) id: vec3<u32>) {
    let bx = id.x * 8u;
    let by = id.y * 2u;
    if (bx >= cv.y_stride || by >= cv.height) { return; }
    var cb = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    var cr = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    for (var row = 0u; row < 2u; row = row + 1u) {
        var ys = array<f32, 8>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (var i = 0u; i < 8u; i = i + 1u) {
            let c = load_display(bx + i, by + row);
            ys[i] = y_of(c);
            let k = i / 2u;
            cb[k] = cb[k] + (-0.1146 * c.r - 0.3854 * c.g + 0.5 * c.b) * 0.25;
            cr[k] = cr[k] + (0.5 * c.r - 0.4542 * c.g - 0.0458 * c.b) * 0.25;
        }
        let yrow = by + row;
        if (yrow < cv.height) {
            let base = (yrow * cv.y_stride + bx) / 4u;
            outbuf[base] = pack4(ys[0], ys[1], ys[2], ys[3]);
            outbuf[base + 1u] = pack4(ys[4], ys[5], ys[6], ys[7]);
        }
    }
    let crow = id.y;
    let cbase = crow * cv.c_stride + bx / 2u;
    let q = 224.0 / 255.0;
    let o = 128.0 / 255.0;
    outbuf[(cv.u_offset + cbase) / 4u] = pack4(cb[0] * q + o, cb[1] * q + o, cb[2] * q + o, cb[3] * q + o);
    outbuf[(cv.v_offset + cbase) / 4u] = pack4(cr[0] * q + o, cr[1] * q + o, cr[2] * q + o, cr[3] * q + o);
}
