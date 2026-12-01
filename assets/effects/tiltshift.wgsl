// Tilt-Shift — Flickline built-in effect (original work, GPL-3.0-or-later).
fn blur_at(uv: vec2<f32>, r: f32) -> vec4<f32> {
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var y = -3; y <= 3; y = y + 1) {
        for (var x = -3; x <= 3; x = x + 1) {
            let o = vec2<f32>(f32(x), f32(y));
            let w = exp(-dot(o, o) / 8.0);
            acc = acc + sample_src_premul(uv + o * r * px()) * w;
            wsum = wsum + w;
        }
    }
    return to_display(acc / wsum);
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let d = abs(uv.y - p_position() / 100.0);
    let band = p_focus() / 200.0;
    let k = smoothstep(band, band + 0.2, d);
    let c = blur_at(uv, k * p_intensity() * 0.1 + 0.001);
    return vec4<f32>(mix(c.rgb, c.rgb * 1.05, k), c.a);
}
