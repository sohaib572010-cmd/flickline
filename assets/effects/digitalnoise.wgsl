// Digital Noise — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let f = floor(fx.time * 24.0);
    let line = step(0.96, hash12(vec2<f32>(floor(uv.y * 120.0), f)));
    let n = hash12(floor(uv * fx.resolution / 2.0) + f);
    let k = p_intensity() / 100.0;
    return vec4<f32>(mix(c.rgb, vec3<f32>(n), clamp(line * 0.8 + 0.15, 0.0, 1.0) * k), c.a);
}
