// Old TV — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv0: vec2<f32>) -> vec4<f32> {
    let t = fx.time * (0.2 + p_speed() / 25.0);
    var uv = uv0;
    uv.x = uv.x + (hash12(vec2<f32>(floor(t * 30.0), 1.0)) - 0.5) * 0.003;
    var c = sample_src(uv);
    let g = luma(c.rgb);
    var col = vec3<f32>(g);
    let scan = 0.85 + 0.15 * sin(uv.y * fx.resolution.y * 1.5);
    let noise = (hash12(uv * fx.resolution + vec2<f32>(t * 91.0, t * 13.0)) - 0.5) * 0.25;
    let flicker = 0.92 + 0.08 * hash12(vec2<f32>(floor(t * 24.0), 7.0));
    let d = (uv - 0.5) * 2.0;
    let vig = 1.0 - smoothstep(0.6, 1.5, length(d * vec2<f32>(1.0, 1.2)));
    let edge = sd_round_box(d, vec2<f32>(0.98, 0.96), 0.15);
    col = (col * scan + noise) * flicker * vig * (1.0 - smoothstep(-0.02, 0.0, edge));
    return vec4<f32>(mix(c.rgb, col, p_intensity() / 100.0), c.a);
}
