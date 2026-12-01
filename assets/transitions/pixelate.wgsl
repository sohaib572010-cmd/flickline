// Pixelate — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let cells = mix(200.0, 10.0, sin(p * 3.14159));
    let g = vec2<f32>(cells * fx.aspect, cells);
    let q = (floor(uv * g) + 0.5) / g;
    return mix(sample_src(q), sample_to(q), step(0.5, p));
}
