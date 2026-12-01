// Hearts — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    var c = sample_src(uv).rgb;
    for (var i = 0; i < 2; i = i + 1) {
        let t = fx.time * (0.08 + p_speed() / 500.0) * (1.0 + f32(i) * 0.5);
        let q = uv + vec2<f32>(0.0, t);
        let p = q * vec2<f32>(fx.aspect, 1.0) * (6.0 + f32(i) * 4.0);
        let cell = floor(p);
        let h = hash22(cell + f32(i) * 3.0);
        let f = (fract(p) - 0.5 - (h - 0.5) * 0.4) * 3.0;
        let d = sd_heart(vec2<f32>(f.x, -f.y) + vec2<f32>(0.0, 0.5));
        let show = step(1.0 - p_intensity() / 100.0, hash12(cell + 9.0));
        c = mix(c, c_tint(), (1.0 - smoothstep(0.0, 0.05, d)) * show * 0.9);
    }
    return vec4<f32>(c, 1.0);
}
