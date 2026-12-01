// Light Leak — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let t = fx.time * (0.05 + p_speed() / 300.0);
    let n = fbm(uv * vec2<f32>(1.5, 0.8) + vec2<f32>(t, t * 0.3));
    let side = smoothstep(0.2, 1.0, 1.0 - uv.x + 0.3 * sin(t * 2.0));
    let leak = vec3<f32>(1.0, 0.45, 0.15) * n * side + vec3<f32>(1.0, 0.2, 0.4) * fbm(uv * 2.0 - t) * smoothstep(0.6, 1.0, uv.y);
    let k = p_intensity() / 100.0;
    return vec4<f32>(1.0 - (1.0 - c.rgb) * (1.0 - leak * k), c.a);
}
