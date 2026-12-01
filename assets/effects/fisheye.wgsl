// Fisheye — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    var d = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    let r = length(d);
    let f = 1.0 + k * 1.5 * r * r;
    d = d / f;
    return sample_src(d / vec2<f32>(fx.aspect, 1.0) + 0.5);
}
