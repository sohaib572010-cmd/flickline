// Wipe Diagonal — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let e = (uv.x + uv.y) * 0.5;
    let m = smoothstep(fx.progress * 1.1 - 0.05, fx.progress * 1.1 + 0.0, e);
    return mix(sample_to(uv), sample_src(uv), m);
}
