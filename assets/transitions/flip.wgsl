// Flip — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let s = abs(cos(p * 3.14159));
    let y = (uv.y - 0.5) / max(s, 1e-3) + 0.5;
    if (y < 0.0 || y > 1.0) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    return select(sample_to(vec2<f32>(uv.x, y)), sample_src(vec2<f32>(uv.x, y)), p < 0.5);
}
