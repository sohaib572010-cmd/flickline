// Lens Flare — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let a = vec2<f32>(fx.aspect, 1.0);
    let sun = vec2<f32>(p_x(), p_y()) / 100.0;
    let d = length((uv - sun) * a);
    var f = vec3<f32>(1.0, 0.9, 0.7) * 0.06 / (d + 0.02);
    let axis = vec2<f32>(0.5) - sun;
    for (var i = 1; i < 6; i = i + 1) {
        let p = sun + axis * f32(i) * 0.45;
        let r = 0.02 + 0.015 * f32(i);
        let g = 1.0 - smoothstep(r * 0.6, r, length((uv - p) * a));
        f = f + vec3<f32>(0.4 + 0.1 * f32(i), 0.6, 1.0 - 0.1 * f32(i)) * g * 0.15;
    }
    let streak = exp(-abs((uv.y - sun.y)) * 120.0) * exp(-abs(uv.x - sun.x) * 3.0) * 0.6;
    f = f + vec3<f32>(0.8, 0.85, 1.0) * streak;
    return vec4<f32>(c.rgb + f * p_intensity() / 100.0, c.a);
}
