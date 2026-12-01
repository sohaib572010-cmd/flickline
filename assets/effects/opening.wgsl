// Opening — Flickline built-in effect (original work, GPL-3.0-or-later).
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
    let p = clamp(fx.time / 1.2, 0.0, 1.0);
    let c = blur_at(uv, (1.0 - p) * 8.0 + 0.001);
    let bars = step(abs(uv.y - 0.5), p * 0.5 + 0.001);
    return vec4<f32>(c.rgb * bars * mix(1.0, p, p_intensity() / 100.0), 1.0);
}
