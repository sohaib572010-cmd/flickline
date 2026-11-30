// Header prepended to every effect/transition shader (ADR-0010).
// Effects implement `fn effect(uv: vec2<f32>) -> vec4<f32>`, transitions
// implement `fn transition(uv: vec2<f32>) -> vec4<f32>`; both work on
// straight sRGB-encoded colors via sample_src()/sample_to().
#include "common.wgsl"

struct Fx {
    resolution: vec2<f32>,
    time: f32,
    duration: f32,
    progress: f32,
    seed: f32,
    intensity: f32,
    aspect: f32,
    p: array<vec4<f32>, 4>,
    colors: array<vec4<f32>, 2>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> fx: Fx;
@group(0) @binding(3) var to_tex: texture_2d<f32>;

fn param(i: u32) -> f32 {
    return fx.p[i / 4u][i % 4u];
}

fn sample_src(uv: vec2<f32>) -> vec4<f32> {
    return to_display(textureSampleLevel(src_tex, samp, uv, 0.0));
}

fn sample_to(uv: vec2<f32>) -> vec4<f32> {
    return to_display(textureSampleLevel(to_tex, samp, uv, 0.0));
}

// Premultiplied-space sampling (for blur-like effects that average).
fn sample_src_premul(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src_tex, samp, uv, 0.0);
}

fn px() -> vec2<f32> {
    return 1.0 / fx.resolution;
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}
