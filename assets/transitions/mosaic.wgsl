// Mosaic — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let g = vec2<f32>(16.0 * fx.aspect, 16.0);
    let cell = floor(uv * g);
    let r = hash12(cell);
    return select(sample_src(uv), sample_to(uv), r < fx.progress);
}
