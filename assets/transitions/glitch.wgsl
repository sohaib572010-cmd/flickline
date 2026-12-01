// Glitch — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv0: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let k = sin(p * 3.14159);
    let f = floor(p * 20.0);
    var uv = uv0;
    let r = hash12(vec2<f32>(floor(uv.y * 30.0), f));
    uv.x = uv.x + step(1.0 - k * 0.6, r) * (r - 0.5) * 0.2;
    let a = vec4<f32>(sample_src(uv + vec2<f32>(0.01 * k, 0.0)).r, sample_src(uv).g, sample_src(uv - vec2<f32>(0.01 * k, 0.0)).b, 1.0);
    let b = vec4<f32>(sample_to(uv + vec2<f32>(0.01 * k, 0.0)).r, sample_to(uv).g, sample_to(uv - vec2<f32>(0.01 * k, 0.0)).b, 1.0);
    return select(b, a, p < 0.5);
}
