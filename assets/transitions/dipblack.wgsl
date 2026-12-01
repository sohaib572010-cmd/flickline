// Dip to Black — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    if (p < 0.5) { return mix(sample_src(uv), vec4<f32>(0.0, 0.0, 0.0, 1.0), p * 2.0); }
    return mix(vec4<f32>(0.0, 0.0, 0.0, 1.0), sample_to(uv), p * 2.0 - 1.0);
}
