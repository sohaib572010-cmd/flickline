// Lens Distortion — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_amount() / 100.0;
    var d = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    let r2 = dot(d, d);
    d = d * (1.0 + k * r2 * 0.8);
    let q = d / vec2<f32>(fx.aspect, 1.0) + 0.5;
    if (q.x < 0.0 || q.y < 0.0 || q.x > 1.0 || q.y > 1.0) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    return sample_src(q);
}
