// Pixelate — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let cells = mix(160.0, 12.0, p_size() / 100.0);
    let g = vec2<f32>(cells * fx.aspect, cells);
    return sample_src((floor(uv * g) + 0.5) / g);
}
