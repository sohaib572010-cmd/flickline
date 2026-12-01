// Ripple — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let d = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    let r = length(d);
    let w = sin(r * 50.0 - p * 30.0) * 0.02 * sin(p * 3.14159);
    let q = uv + normalize(d + 1e-5) * w;
    return mix(sample_src(q), sample_to(q), smoothstep(0.2, 0.8, p));
}
