// Spin — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let a = vec2<f32>(fx.aspect, 1.0);
    let ang = (p - 0.5) * 6.28318 * 0.5;
    let s = 1.0 + sin(p * 3.14159) * 0.6;
    let q = rot2(ang) * ((uv - 0.5) * a) * s / a + 0.5;
    let c = select(sample_to(q), sample_src(q), p < 0.5);
    if (q.x < 0.0 || q.y < 0.0 || q.x > 1.0 || q.y > 1.0) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    return c;
}
