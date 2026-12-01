// Squeeze — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let ya = (uv.y - 0.5) / max(1.0 - p, 1e-3) + 0.5;
    if (p < 0.5 && ya >= 0.0 && ya <= 1.0) { return sample_src(vec2<f32>(uv.x, ya)); }
    let yb = (uv.y - 0.5) / max(p, 1e-3) + 0.5;
    if (yb >= 0.0 && yb <= 1.0) { return sample_to(vec2<f32>(uv.x, yb)); }
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
