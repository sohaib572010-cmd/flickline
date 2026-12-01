// Confetti — Flickline built-in effect (original work, GPL-3.0-or-later).
fn particle_layer(uv: vec2<f32>, scale: f32, t: f32, seed: f32) -> vec2<f32> {
    // returns (intensity, cell hash)
    let p = uv * vec2<f32>(fx.aspect, 1.0) * scale;
    let cell = floor(p);
    let h = hash22(cell + seed);
    let f = fract(p) - 0.5 - (h - 0.5) * 0.6;
    return vec2<f32>(length(f), hash12(cell + seed * 3.1));
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    var c = sample_src(uv).rgb;
    for (var i = 0; i < 3; i = i + 1) {
        let t = fx.time * (0.1 + p_speed() / 400.0) * (1.0 + f32(i) * 0.3);
        let q = uv + vec2<f32>(0.0, -t);
        let p = q * vec2<f32>(fx.aspect, 1.0) * (9.0 + f32(i) * 5.0);
        let cell = floor(p);
        let h = hash22(cell + f32(i) * 13.0);
        var f = fract(p) - 0.5 - (h - 0.5) * 0.5;
        f = rot2(fx.time * (2.0 + h.x * 4.0) + h.y * 6.0) * f;
        let d = sd_round_box(f, vec2<f32>(0.12, 0.05 + 0.04 * sin(fx.time * 5.0 + h.x * 9.0)), 0.01);
        let show = step(1.0 - p_intensity() / 100.0, hash12(cell + 2.0));
        let col = hsl2rgb(vec3<f32>(h.x, 0.85, 0.6));
        c = mix(c, col, (1.0 - smoothstep(0.0, 0.02, d)) * show);
    }
    return vec4<f32>(c, 1.0);
}
