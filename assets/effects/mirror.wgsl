// Mirror — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    var q = uv;
    q.x = 0.5 - abs(q.x - 0.5);
    if (p_mode() > 0.5) { q.y = 0.5 - abs(q.y - 0.5); }
    return sample_src(q);
}
