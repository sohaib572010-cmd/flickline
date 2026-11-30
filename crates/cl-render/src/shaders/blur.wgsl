// Dual-Kawase blur passes (downsample / upsample) on premultiplied textures.
#include "common.wgsl"

struct Blur {
    texel: vec2<f32>,
    offset: f32,
    _p: f32,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> b: Blur;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

@fragment
fn fs_down(in: VsOut) -> @location(0) vec4<f32> {
    let h = b.texel * 0.5 * b.offset;
    var s = textureSample(tex, samp, in.uv) * 4.0;
    s = s + textureSample(tex, samp, in.uv - h);
    s = s + textureSample(tex, samp, in.uv + h);
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(h.x, -h.y));
    s = s + textureSample(tex, samp, in.uv - vec2<f32>(h.x, -h.y));
    return s / 8.0;
}

@fragment
fn fs_up(in: VsOut) -> @location(0) vec4<f32> {
    let h = b.texel * 0.5 * b.offset;
    var s = textureSample(tex, samp, in.uv + vec2<f32>(-h.x * 2.0, 0.0));
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(-h.x, h.y)) * 2.0;
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(0.0, h.y * 2.0));
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(h.x, h.y)) * 2.0;
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(h.x * 2.0, 0.0));
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(h.x, -h.y)) * 2.0;
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(0.0, -h.y * 2.0));
    s = s + textureSample(tex, samp, in.uv + vec2<f32>(-h.x, -h.y)) * 2.0;
    return s / 12.0;
}

@fragment
fn fs_copy(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv);
}
