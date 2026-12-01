// VHS — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv0: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    let t = fx.time * (0.5 + p_speed() / 50.0);
    var uv = uv0;
    let band = step(0.97, fract(uv.y * 0.6 - t * 0.3));
    uv.x = uv.x + band * 0.02 * k + (hash12(vec2<f32>(floor(uv.y * 240.0), floor(t * 20.0))) - 0.5) * 0.004 * k;
    let r = sample_src(uv + vec2<f32>(0.004 * k, 0.0)).r;
    let g = sample_src(uv).g;
    let b = sample_src(uv - vec2<f32>(0.004 * k, 0.0)).b;
    var col = vec3<f32>(r, g, b);
    col = mix(col, vec3<f32>(luma(col)), 0.2 * k);
    col = col + (hash12(uv * fx.resolution + t) - 0.5) * 0.12 * k + band * 0.25 * k;
    return vec4<f32>(col, sample_src(uv0).a);
}
