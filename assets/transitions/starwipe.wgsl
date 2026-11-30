// Star Wipe — Cutline built-in transition (original work, MPL-2.0).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let q = (uv - 0.5) * vec2<f32>(fx.aspect, 1.0);
    let d = sd_star5(q, fx.progress * 1.4, 0.45);
    return mix(sample_to(uv), sample_src(uv), smoothstep(-0.005, 0.005, d));
}
