// Push Right — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let dir = vec2<f32>(-1.0, 0.0);
    let qa = uv + dir * fx.progress;
    let qb = uv - dir * (1.0 - fx.progress);
    if (qb.x >= 0.0 && qb.x <= 1.0 && qb.y >= 0.0 && qb.y <= 1.0) { return sample_to(qb); }
    return sample_src(qa);
}
