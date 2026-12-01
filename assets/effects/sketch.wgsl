// Sketch — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let o = px() * 1.5;
    let l0 = luma(sample_src(uv).rgb);
    let lx = luma(sample_src(uv + vec2<f32>(o.x, 0.0)).rgb);
    let ly = luma(sample_src(uv + vec2<f32>(0.0, o.y)).rgb);
    let e = clamp(1.0 - (abs(l0 - lx) + abs(l0 - ly)) * 6.0, 0.0, 1.0);
    let hatch = 0.9 + 0.1 * step(0.5, fract((uv.x + uv.y) * fx.resolution.y / 6.0)) * step(l0, 0.5);
    let s = vec3<f32>(e * hatch);
    let c = sample_src(uv);
    return vec4<f32>(mix(c.rgb, s, p_intensity() / 100.0), c.a);
}
