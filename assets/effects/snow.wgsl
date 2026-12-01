// Snow — Flickline built-in effect (original work, GPL-3.0-or-later).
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
        let s = 8.0 + f32(i) * 7.0;
        let t = fx.time * (0.05 + p_speed() / 600.0) * (1.0 + f32(i) * 0.4);
        let q = uv + vec2<f32>(sin(fx.time * 0.7 + f32(i)) * 0.02, -t);
        let pl = particle_layer(q, s, t, f32(i) * 11.0);
        let show = step(1.0 - p_intensity() / 100.0, pl.y);
        c = mix(c, vec3<f32>(1.0), (1.0 - smoothstep(0.03, 0.08, pl.x)) * show * 0.9);
    }
    return vec4<f32>(c, 1.0);
}
