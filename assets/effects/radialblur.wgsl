// Spin Blur — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = p_intensity() / 100.0 * 0.25;
    var acc = vec4<f32>(0.0);
    let d = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    for (var i = 0; i < 24; i = i + 1) {
        let t = (f32(i) / 23.0 - 0.5) * a;
        let q = rot2(t) * d;
        acc = acc + sample_src_premul(q / vec2<f32>(fx.aspect, 1.0) + 0.5);
    }
    return to_display(acc / 24.0);
}
