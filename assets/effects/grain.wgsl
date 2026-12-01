// Film Grain — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let s = 1.0 + p_size() / 25.0;
    let n = value_noise(uv * fx.resolution / s + vec2<f32>(fx.time * 137.0, fx.time * 71.0)) - 0.5;
    let l = luma(c.rgb);
    let amt = p_intensity() / 100.0 * 0.35 * (1.0 - abs(l - 0.5));
    return vec4<f32>(c.rgb + vec3<f32>(n * amt), c.a);
}
