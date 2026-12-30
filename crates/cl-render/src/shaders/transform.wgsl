// Draws a prepared clip texture as a transformed quad into the canvas target.
#include "common.wgsl"

struct Xform {
    center: vec2<f32>,
    half_size: vec2<f32>,
    out_size: vec2<f32>,
    rotation: f32,
    opacity: f32,
    // Shift of the corners tl, tr, bl, br (in halves) and their depth.
    corners: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> x: Xform;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0));
    let c = corners[i];
    let k = x.corners[u32(c.x > 0.0) + 2u * u32(c.y > 0.0)];
    let p = x.center + rot2(x.rotation) * ((c + k.xy) * x.half_size);
    var o: VsOut;
    let q = vec2<f32>(p.x / x.out_size.x * 2.0 - 1.0, 1.0 - p.y / x.out_size.y * 2.0);
    o.pos = vec4<f32>(q * k.z, 0.0, k.z);
    o.uv = c * 0.5 + 0.5;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv) * x.opacity;
}
