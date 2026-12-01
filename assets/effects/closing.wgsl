// Closing — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let p = clamp((fx.duration - fx.time) / 1.2, 0.0, 1.0);
    let c = sample_src(uv);
    let r = length((uv - 0.5) * vec2<f32>(fx.aspect, 1.0));
    let iris = 1.0 - smoothstep(p * 1.0 - 0.02, p * 1.0, r);
    return vec4<f32>(c.rgb * mix(1.0, iris, p_intensity() / 100.0), 1.0);
}
