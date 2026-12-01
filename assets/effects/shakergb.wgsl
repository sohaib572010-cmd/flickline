// Shake + RGB — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    let f = floor(fx.time * (6.0 + p_speed() / 4.0));
    let o = (hash22(vec2<f32>(f, 1.7)) - 0.5) * 0.04 * k;
    let s = 1.0 - 0.04 * k;
    let q = (uv - 0.5) * s + 0.5 + o;
    let r = sample_src(q + vec2<f32>(0.01 * k, 0.0)).r;
    let g = sample_src(q).g;
    let b = sample_src(q - vec2<f32>(0.01 * k, 0.0)).b;
    return vec4<f32>(r, g, b, 1.0);
}
