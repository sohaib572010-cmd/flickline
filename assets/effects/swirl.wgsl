// Swirl — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = vec2<f32>(fx.aspect, 1.0);
    let d = (uv - 0.5) * a;
    let r = length(d);
    let R = p_radius() / 100.0 * 0.7 + 0.05;
    let t = max(R - r, 0.0) / R;
    let q = rot2(t * t * p_intensity() / 100.0 * 6.0) * d;
    return sample_src(q / a + 0.5);
}
