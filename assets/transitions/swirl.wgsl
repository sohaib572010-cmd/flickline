// Swirl — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let a = vec2<f32>(fx.aspect, 1.0);
    let d = (uv - 0.5) * a;
    let r = length(d);
    let ang = sin(p * 3.14159) * 8.0 * max(0.6 - r, 0.0);
    let q = rot2(ang) * d / a + 0.5;
    return mix(sample_src(q), sample_to(q), smoothstep(0.3, 0.7, p));
}
