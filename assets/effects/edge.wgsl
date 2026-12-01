// Edge Detect — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let o = px();
    let tl = luma(sample_src(uv + vec2<f32>(-o.x, -o.y)).rgb);
    let t = luma(sample_src(uv + vec2<f32>(0.0, -o.y)).rgb);
    let tr = luma(sample_src(uv + vec2<f32>(o.x, -o.y)).rgb);
    let l = luma(sample_src(uv + vec2<f32>(-o.x, 0.0)).rgb);
    let r = luma(sample_src(uv + vec2<f32>(o.x, 0.0)).rgb);
    let bl = luma(sample_src(uv + vec2<f32>(-o.x, o.y)).rgb);
    let b = luma(sample_src(uv + vec2<f32>(0.0, o.y)).rgb);
    let br = luma(sample_src(uv + vec2<f32>(o.x, o.y)).rgb);
    let gx = -tl - 2.0 * l - bl + tr + 2.0 * r + br;
    let gy = -tl - 2.0 * t - tr + bl + 2.0 * b + br;
    let e = clamp(length(vec2<f32>(gx, gy)) * 2.0, 0.0, 1.0);
    let c = sample_src(uv);
    return vec4<f32>(mix(c.rgb, vec3<f32>(e) * c_tint(), p_intensity() / 100.0), c.a);
}
