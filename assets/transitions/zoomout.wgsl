// Zoom Out — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let a = sample_src((uv - 0.5) * (1.0 + p * 0.8) + 0.5);
    let b = sample_to((uv - 0.5) / (1.0 + (1.0 - p) * 1.5) + 0.5);
    return mix(a, b, smoothstep(0.3, 0.7, p));
}
