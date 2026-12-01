// Flash — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let base = select(sample_to(uv), sample_src(uv), p < 0.5);
    let f = exp(-abs(p - 0.5) * 10.0);
    return mix(base, vec4<f32>(1.0), f);
}
