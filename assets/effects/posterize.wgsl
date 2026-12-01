// Posterize — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let n = floor(p_levels());
    return vec4<f32>(floor(c.rgb * n + 0.5) / n, c.a);
}
