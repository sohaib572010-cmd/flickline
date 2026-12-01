// Clock Wipe — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let d = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    let a = fract(atan2(d.x, -d.y) / 6.28318 + 1.0);
    return select(sample_src(uv), sample_to(uv), a < fx.progress);
}
