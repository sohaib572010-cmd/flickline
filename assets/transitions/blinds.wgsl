// Blinds — Cutline built-in transition (original work, MPL-2.0).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let f = fract(uv.x * 10.0);
    return select(sample_src(uv), sample_to(uv), f < fx.progress);
}
