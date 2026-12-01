// Sparkles — Flickline built-in effect (original work, GPL-3.0-or-later).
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
    for (var i = 0; i < 2; i = i + 1) {
        let pl = particle_layer(uv, 10.0 + f32(i) * 8.0, 0.0, f32(i) * 5.0);
        let tw = pow(0.5 + 0.5 * sin(fx.time * (2.0 + p_speed() / 10.0) + pl.y * 40.0), 6.0);
        let show = step(1.0 - p_intensity() / 100.0, pl.y);
        let star = 0.004 / (pl.x * pl.x + 0.002);
        c = c + c_tint() * star * tw * show * 0.08;
    }
    return vec4<f32>(c, 1.0);
}
