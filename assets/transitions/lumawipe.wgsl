// Luma Wipe — Flickline built-in transition (original work, GPL-3.0-or-later).
fn pattern(uv: vec2<f32>, kind: f32) -> f32 {
    if (kind < 0.5) { return fbm(uv * 3.0); }
    if (kind < 1.5) { return length((uv - 0.5) * vec2<f32>(fx.aspect, 1.0)) * 1.3; }
    if (kind < 2.5) { return fract(atan2(uv.y - 0.5, uv.x - 0.5) / 6.28318 + 0.5); }
    return (sin(uv.x * 20.0) * 0.5 + 0.5) * 0.3 + uv.x * 0.7;
}
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let l = pattern(uv, floor(p_pattern()));
    let m = smoothstep(fx.progress * 1.2 - 0.1, fx.progress * 1.2, l);
    return mix(sample_to(uv), sample_src(uv), m);
}
