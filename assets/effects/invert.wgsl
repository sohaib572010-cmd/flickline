// Invert — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    return vec4<f32>(mix(c.rgb, 1.0 - c.rgb, p_intensity() / 100.0), c.a);
}
