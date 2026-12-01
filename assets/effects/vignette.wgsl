// Vignette — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let d = length((uv - 0.5) * vec2<f32>(fx.aspect, 1.0)) / length(vec2<f32>(fx.aspect, 1.0) * 0.5);
    let s = 1.0 - p_size() / 100.0 * 0.6;
    let v = smoothstep(s - 0.4, s + 0.3, d);
    return vec4<f32>(mix(c.rgb, c_tint(), v * p_intensity() / 100.0), c.a);
}
