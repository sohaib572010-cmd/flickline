// Bokeh Glow — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let base = sample_src(uv);
    var acc = vec3<f32>(0.0);
    let r = p_intensity() * 0.25;
    for (var i = 0; i < 16; i = i + 1) {
        let a = f32(i) * 0.3927;
        let o = vec2<f32>(cos(a), sin(a)) * r * px();
        let s = sample_src(uv + o).rgb;
        acc = acc + max(s - vec3<f32>(p_threshold() / 100.0), vec3<f32>(0.0));
    }
    return vec4<f32>(base.rgb + acc / 16.0 * 2.5, base.a);
}
