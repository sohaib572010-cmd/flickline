// Ink Spread — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let d = length((uv - 0.5) * vec2<f32>(fx.aspect, 1.0)) + (fbm(uv * 6.0) - 0.5) * 0.3;
    let R = fx.progress * 1.2;
    return mix(sample_to(uv), sample_src(uv), smoothstep(R - 0.03, R + 0.03, d));
}
