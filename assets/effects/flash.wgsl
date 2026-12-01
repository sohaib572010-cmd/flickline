// Flash — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let ph = fract(fx.time * (0.3 + p_speed() / 40.0));
    let f = exp(-ph * 8.0) * p_intensity() / 100.0;
    return vec4<f32>(mix(c.rgb, vec3<f32>(1.0), f), c.a);
}
