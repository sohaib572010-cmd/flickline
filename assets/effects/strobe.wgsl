// Strobe — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let on = step(0.5, fract(fx.time * (1.0 + p_speed() / 8.0)));
    let k = p_intensity() / 100.0;
    return vec4<f32>(mix(c.rgb, c.rgb * (0.25 + 1.6 * on), k), c.a);
}
