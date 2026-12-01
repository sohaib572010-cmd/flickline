// Heart Wipe — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let q = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0) / max(fx.progress * 1.8, 1e-3);
    let d = sd_heart(vec2<f32>(q.x, -q.y) + vec2<f32>(0.0, 0.5));
    return mix(sample_to(uv), sample_src(uv), smoothstep(-0.01, 0.01, d));
}
