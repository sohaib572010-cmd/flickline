// Glow — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let base = sample_src(uv);
    var acc = vec3<f32>(0.0);
    var w = 0.0;
    for (var i = 0; i < 24; i = i + 1) {
        let a = f32(i) * 2.39996;
        let r = sqrt(f32(i) / 24.0) * p_radius() * 0.6;
        let s = sample_src(uv + vec2<f32>(cos(a), sin(a)) * r * px()).rgb;
        acc = acc + s * s;
        w = w + 1.0;
    }
    return vec4<f32>(1.0 - (1.0 - base.rgb) * (1.0 - acc / w * p_intensity() / 70.0), base.a);
}
