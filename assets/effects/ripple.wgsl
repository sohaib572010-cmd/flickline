// Ripple — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = vec2<f32>(fx.aspect, 1.0);
    let d = (uv - 0.5) * a;
    let r = length(d);
    let w = sin(r * 40.0 - fx.time * p_speed() / 6.0) * p_intensity() / 100.0 * 0.015 / (1.0 + r * 4.0);
    return sample_src(uv + normalize(d + 1e-5) / a * w);
}
