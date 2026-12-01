// Fireworks — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    var c = sample_src(uv).rgb;
    let a = vec2<f32>(fx.aspect, 1.0);
    for (var i = 0; i < 3; i = i + 1) {
        let period = 2.0 + f32(i) * 0.7;
        let t = fx.time * (0.6 + p_speed() / 60.0) + f32(i) * 0.9;
        let n = floor(t / period);
        let ph = fract(t / period);
        let cen = vec2<f32>(0.2 + 0.6 * hash12(vec2<f32>(n, f32(i))), 0.2 + 0.35 * hash12(vec2<f32>(f32(i), n)));
        let col = hsl2rgb(vec3<f32>(hash12(vec2<f32>(n, 4.0 + f32(i))), 0.9, 0.6));
        let d = (uv - cen) * a;
        var glow = 0.0;
        for (var k = 0; k < 24; k = k + 1) {
            let ang = f32(k) * 0.2618;
            let r = ph * 0.25;
            let pp = vec2<f32>(cos(ang), sin(ang)) * r + vec2<f32>(0.0, ph * ph * 0.06);
            glow = glow + 0.00015 / (dot(d - pp, d - pp) + 0.0002);
        }
        c = c + col * glow * (1.0 - ph) * p_intensity() / 100.0;
    }
    return vec4<f32>(c, 1.0);
}
