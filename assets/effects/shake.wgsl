// Shake — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    let t = fx.time * (5.0 + p_speed() / 5.0);
    let o = vec2<f32>(value_noise(vec2<f32>(t, 0.0)) - 0.5, value_noise(vec2<f32>(0.0, t)) - 0.5) * 0.05 * k;
    let s = 1.0 - 0.05 * k;
    return sample_src((uv - 0.5) * s + 0.5 + o);
}
