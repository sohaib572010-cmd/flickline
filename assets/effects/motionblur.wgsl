// Motion Blur — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = radians(p_angle());
    let dir = vec2<f32>(cos(a), sin(a)) * p_intensity() * 0.6 * px();
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 24; i = i + 1) {
        acc = acc + sample_src_premul(uv + dir * (f32(i) / 23.0 - 0.5));
    }
    return to_display(acc / 24.0);
}
