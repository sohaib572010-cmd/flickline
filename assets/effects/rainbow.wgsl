// Rainbow Sweep — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let h = fract(uv.x * 0.7 + uv.y * 0.3 - fx.time * p_speed() / 100.0);
    let rb = hsl2rgb(vec3<f32>(h, 0.9, 0.55));
    return vec4<f32>(mix(c.rgb, 1.0 - (1.0 - c.rgb) * (1.0 - rb), p_intensity() / 100.0), c.a);
}
