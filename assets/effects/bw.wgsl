// Black & White — Cutline built-in effect (original work, MPL-2.0).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let g = (luma(c.rgb) - 0.5) * (0.5 + p_contrast() / 50.0) + 0.5;
    return vec4<f32>(mix(c.rgb, vec3<f32>(g), p_intensity() / 100.0), c.a);
}
