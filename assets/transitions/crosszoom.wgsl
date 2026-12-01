// Cross Zoom — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let strength = sin(p * 3.14159) * 0.4;
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let s = 1.0 - strength * f32(i) / 15.0;
        let q = (uv - 0.5) * s + 0.5;
        acc = acc + mix(sample_src(q), sample_to(q), smoothstep(0.35, 0.65, p));
    }
    return acc / 16.0;
}
