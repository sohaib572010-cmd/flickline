// Doorway — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let half = abs(uv.x - 0.5);
    let open = p * 0.5;
    if (half < open) {
        let s = 0.7 + 0.3 * p;
        return sample_to((uv - 0.5) * s + 0.5);
    }
    let side = sign(uv.x - 0.5);
    let x = 0.5 + side * (half - open) / max(1.0 - p, 1e-3) * 1.0;
    return sample_src(vec2<f32>(clamp(x, 0.0, 1.0), uv.y)) * (1.0 - p * 0.5);
}
