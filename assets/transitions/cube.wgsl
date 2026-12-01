// Cube — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let edge = 1.0 - p;
    if (uv.x < edge) {
        let x = uv.x / max(edge, 1e-3);
        let sh = 1.0 + (1.0 - x) * p * 0.3;
        return sample_src(vec2<f32>(x, (uv.y - 0.5) / sh + 0.5)) * (1.0 - p * 0.5);
    }
    let x = (uv.x - edge) / max(p, 1e-3);
    let sh = 1.0 + x * (1.0 - p) * 0.3;
    return sample_to(vec2<f32>(x, (uv.y - 0.5) / sh + 0.5)) * (0.5 + p * 0.5);
}
