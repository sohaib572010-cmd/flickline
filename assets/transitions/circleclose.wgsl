// Circle Close — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let r = length((uv - 0.5) * vec2<f32>(fx.aspect, 1.0));
    let R = (1.0 - fx.progress) * length(vec2<f32>(fx.aspect, 1.0) * 0.5);
    return mix(sample_src(uv), sample_to(uv), smoothstep(R - 0.01, R + 0.01, r));
}
