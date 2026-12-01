// Block Glitch — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv0: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    let f = floor(fx.time * (4.0 + p_speed() / 5.0));
    let blk = floor(uv0 * vec2<f32>(16.0, 9.0));
    let r = hash12(blk + f * 1.37);
    var uv = uv0;
    if (r < 0.15 * k) {
        uv = uv + (hash22(blk + f) - 0.5) * 0.1;
    }
    var c = sample_src(uv);
    if (r < 0.05 * k) { c = vec4<f32>(c.gbr, c.a); }
    return c;
}
