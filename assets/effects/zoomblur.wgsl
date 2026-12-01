// Zoom Blur — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0 * (0.6 + 0.4 * sin(fx.time * p_speed() * 0.1));
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 24; i = i + 1) {
        let s = 1.0 - k * 0.25 * f32(i) / 23.0;
        acc = acc + sample_src_premul((uv - 0.5) * s + 0.5);
    }
    return to_display(acc / 24.0);
}
