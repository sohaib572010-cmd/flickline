// Rotate 3D — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> {
    let p = fx.progress;
    let ang = p * 3.14159;
    let cx = cos(ang);
    let w = abs(cx);
    let x = (uv.x - 0.5) / max(w, 1e-3) + 0.5;
    let persp = 1.0 + (uv.x - 0.5) * sin(ang) * 0.4 * sign(cx);
    let y = (uv.y - 0.5) * persp + 0.5;
    if (x < 0.0 || x > 1.0 || y < 0.0 || y > 1.0) { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
    if (cx > 0.0) { return sample_src(vec2<f32>(x, y)); }
    return sample_to(vec2<f32>(1.0 - x, y));
}
