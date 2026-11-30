// Separable/non-separable blend of a layer onto the accumulator (W3C
// compositing, blend computed on straight sRGB-encoded colors).
#include "common.wgsl"

struct Comp {
    mode: u32,
    opacity: f32,
    _p0: f32,
    _p1: f32,
};

@group(0) @binding(0) var dst_tex: texture_2d<f32>;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var<uniform> c: Comp;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.pos.xy);
    let d = to_display(textureLoad(dst_tex, p, 0));
    var s = to_display(textureLoad(src_tex, p, 0));
    s.a = s.a * c.opacity;
    let b = blend_mode(c.mode, d.rgb, s.rgb);
    let cs = (1.0 - d.a) * s.rgb + d.a * clamp(b, vec3<f32>(0.0), vec3<f32>(1.0));
    let a = s.a + d.a * (1.0 - s.a);
    let co = s.a * cs + d.a * d.rgb * (1.0 - s.a);
    if (a <= 1e-6) { return vec4<f32>(0.0); }
    return from_display(vec4<f32>(co / a, a));
}
