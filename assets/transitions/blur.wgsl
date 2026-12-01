// Blur — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let r = sin(p * 3.14159) * 30.0;
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let a = f32(i) * 2.39996;
        let o = vec2<f32>(cos(a), sin(a)) * sqrt(f32(i) / 16.0) * r * px();
        acc = acc + mix(sample_src(uv + o), sample_to(uv + o), p);
    }
    return acc / 16.0;
}
