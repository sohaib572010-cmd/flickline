// Burn — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let n = fbm(uv * 4.0 + 3.0);
    let t = fx.progress * 1.3 - 0.15;
    let m = smoothstep(t - 0.02, t + 0.02, n);
    let edge = (1.0 - smoothstep(0.0, 0.08, abs(n - t))) * step(0.01, fx.progress) * step(fx.progress, 0.99);
    let c = mix(sample_to(uv), sample_src(uv), m);
    return vec4<f32>(c.rgb + vec3<f32>(1.0, 0.45, 0.1) * edge * 1.5, 1.0);
}
