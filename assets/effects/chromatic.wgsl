// Chromatic Aberration — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let d = (uv - 0.5);
    let k = p_intensity() / 100.0 * 0.02;
    let r = sample_src(uv + d * k).r;
    let g = sample_src(uv).g;
    let b = sample_src(uv - d * k).b;
    return vec4<f32>(r, g, b, sample_src(uv).a);
}
