// RGB Split — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0 * 0.03 * (0.6 + 0.4 * sin(fx.time * p_speed() / 10.0));
    let r = sample_src(uv + vec2<f32>(k, 0.0)).r;
    let g = sample_src(uv + vec2<f32>(0.0, k * 0.3)).g;
    let b = sample_src(uv - vec2<f32>(k, 0.0)).b;
    return vec4<f32>(r, g, b, 1.0);
}
