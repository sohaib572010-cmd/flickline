// Tint, outline and shadow of a cut-out picture. The output is larger than
// the input by `pad` on each side.
#include "common.wgsl"

struct Look {
    size: vec2<f32>,
    pad: f32,
    outline: f32,
    tint: vec4<f32>,
    outline_color: vec4<f32>,
    shadow_color: vec4<f32>,
    shadow_offset: vec2<f32>,
    shadow_blur: f32,
    _p: f32,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: Look;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

fn at(p: vec2<f32>) -> vec4<f32> {
    let inner = u.size - 2.0 * u.pad;
    let q = p - u.pad;
    // Fades out over the last pixel instead of smearing the edge.
    let e = clamp(min(q, inner - q) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSampleLevel(tex, samp, q / inner, 0.0) * e.x * e.y;
}

// Shape grown by the outline.
fn grown(p: vec2<f32>) -> f32 {
    var a = at(p).a;
    if (u.outline <= 0.0) { return a; }
    for (var r = 0; r < 3; r = r + 1) {
        let d = u.outline * f32(r + 1) / 3.0;
        for (var i = 0; i < 24; i = i + 1) {
            let t = (f32(i) + f32(r) * 0.33) * 0.2617993878;
            a = max(a, at(p + vec2<f32>(cos(t), sin(t)) * d).a);
        }
    }
    return a;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.uv * u.size;
    var c = at(p);
    c = vec4<f32>(mix(c.rgb, srgb_to_linear(u.tint.rgb) * c.a, u.tint.a), c.a);
    if (u.outline > 0.0) {
        let o = from_display(u.outline_color) * grown(p);
        c = c + o * (1.0 - c.a);
    }
    if (u.shadow_color.a > 0.0) {
        var s = 0.0;
        let q = p - u.shadow_offset;
        if (u.shadow_blur < 0.5) {
            s = grown(q);
        } else {
            for (var i = 0; i < 40; i = i + 1) {
                let r = sqrt((f32(i) + 0.5) / 40.0) * u.shadow_blur;
                let t = f32(i) * 2.39996323 + hash12(p) * 6.2831853;
                s = s + at(q + vec2<f32>(cos(t), sin(t)) * r).a;
            }
            s = s / 40.0;
        }
        c = c + from_display(u.shadow_color) * s * (1.0 - c.a);
    }
    return c;
}
