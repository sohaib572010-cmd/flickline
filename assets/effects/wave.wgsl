// Wave — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0 * 0.03;
    let f = 4.0 + p_frequency() / 5.0;
    let q = uv + vec2<f32>(sin(uv.y * f + fx.time * p_speed() / 10.0), cos(uv.x * f * 0.7 + fx.time * p_speed() / 12.0)) * k;
    return sample_src(q);
}
