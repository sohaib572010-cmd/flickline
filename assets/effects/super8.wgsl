// Super 8 — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv0: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    let f = floor(fx.time * 18.0);
    let weave = (hash22(vec2<f32>(f, 3.0)) - 0.5) * vec2<f32>(0.004, 0.008) * k;
    let uv = uv0 + weave;
    var c = sample_src(uv).rgb;
    c = vec3<f32>(c.r * 1.08 + 0.03, c.g * 1.0 + 0.01, c.b * 0.85);
    c = mix(vec3<f32>(luma(c)), c, 0.8);
    let dust = step(0.9985, hash12(floor(uv * fx.resolution / 3.0) + f * 17.0));
    let hair = step(0.997, hash12(vec2<f32>(floor(uv.x * 200.0), f)));
    c = c - vec3<f32>(dust * 0.6 + hair * 0.2) * k;
    let vig = 1.0 - smoothstep(0.4, 0.9, length((uv - 0.5) * vec2<f32>(fx.aspect * 0.8, 1.0)));
    c = c * mix(1.0, vig, 0.7 * k) * (0.95 + 0.05 * hash12(vec2<f32>(f, 9.0)));
    return vec4<f32>(mix(sample_src(uv0).rgb, c, k), 1.0);
}
