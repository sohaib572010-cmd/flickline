// Slide Right — Cutline built-in transition (original work, MPL-2.0).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let dir = vec2<f32>(-1.0, 0.0);
    let q = uv - dir * (1.0 - fx.progress);
    if (q.x >= 0.0 && q.x <= 1.0 && q.y >= 0.0 && q.y <= 1.0) { return sample_to(q); }
    return sample_src(uv);
}
