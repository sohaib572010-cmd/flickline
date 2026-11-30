// Zoom Lens — Cutline built-in effect (original work, MPL-2.0).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let s = 1.0 - p_intensity() / 100.0 * 0.4 * fx.progress;
    return sample_src((uv - 0.5) * s + 0.5);
}
