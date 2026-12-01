// Halftone — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let s = mix(120.0, 30.0, p_size() / 100.0);
    let p = rot2(0.785) * (uv * vec2<f32>(fx.aspect, 1.0) * s);
    let cell = fract(p) - 0.5;
    let l = luma(c.rgb);
    let d = length(cell) - sqrt(1.0 - l) * 0.6;
    let ink = 1.0 - smoothstep(-0.05, 0.05, d);
    let ht = mix(vec3<f32>(1.0), c.rgb * 0.6, ink);
    return vec4<f32>(mix(c.rgb, ht, p_intensity() / 100.0), c.a);
}
