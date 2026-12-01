// Pixel Sort — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    var best = sample_src(uv);
    let len = p_intensity() * 0.004;
    for (var i = 1; i < 24; i = i + 1) {
        let s = sample_src(uv - vec2<f32>(0.0, len * f32(i) / 24.0));
        if (luma(s.rgb) > p_threshold() / 100.0 && luma(s.rgb) > luma(best.rgb)) { best = s; }
    }
    return best;
}
