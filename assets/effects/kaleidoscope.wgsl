// Kaleidoscope — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = vec2<f32>(fx.aspect, 1.0);
    let d = (uv - 0.5) * a;
    let n = floor(p_segments());
    var ang = atan2(d.y, d.x) + fx.time * p_speed() / 100.0;
    let seg = 6.28318 / n;
    ang = abs((ang - seg * floor(ang / seg)) - seg * 0.5);
    let q = vec2<f32>(cos(ang), sin(ang)) * length(d);
    return sample_src(fract(q / a + 0.5));
}
