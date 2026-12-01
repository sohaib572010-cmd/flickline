// Mosaic — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let s = mix(0.01, 0.06, p_size() / 100.0);
    let p = uv * vec2<f32>(fx.aspect, 1.0) / s;
    let r = vec2<f32>(1.0, 1.732);
    let h = r * 0.5;
    let a = (p - r * floor(p / r)) - h;
    let b = (p - h - r * floor((p - h) / r)) - h;
    var cen: vec2<f32>;
    if (dot(a, a) < dot(b, b)) { cen = p - a; } else { cen = p - b; }
    return sample_src(cen * s / vec2<f32>(fx.aspect, 1.0));
}
