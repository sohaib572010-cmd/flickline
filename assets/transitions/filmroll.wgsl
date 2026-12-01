// Film Roll — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let y = uv.y + p * 1.05;
    var c: vec4<f32>;
    if (y < 1.0) { c = sample_src(vec2<f32>(uv.x, y)); }
    else if (y < 1.05) { c = vec4<f32>(0.02, 0.02, 0.02, 1.0); }
    else { c = sample_to(vec2<f32>(uv.x, y - 1.05)); }
    let hole = step(fract(uv.y * 12.0 + p * 12.6), 0.5) * step(abs(uv.x - 0.5), 0.5) * step(0.47, abs(uv.x - 0.5));
    return mix(c, vec4<f32>(0.0, 0.0, 0.0, 1.0), hole * sin(p * 3.14159));
}
