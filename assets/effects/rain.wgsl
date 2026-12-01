// Rain — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    var c = sample_src(uv).rgb * 0.85;
    let t = fx.time * (1.0 + p_speed() / 25.0);
    for (var i = 0; i < 3; i = i + 1) {
        let s = vec2<f32>(60.0 + f32(i) * 30.0, 3.0);
        var q = uv * s;
        q.y = q.y + t * (4.0 + f32(i));
        q.x = q.x + q.y * 0.15;
        let cell = floor(q);
        let h = hash12(cell + f32(i) * 7.0);
        let f = fract(q);
        let drop = step(1.0 - p_intensity() / 160.0, h) * (1.0 - smoothstep(0.0, 0.08, abs(f.x - 0.5))) * smoothstep(0.0, 0.6, f.y) * (1.0 - f.y);
        c = c + vec3<f32>(0.6, 0.7, 0.8) * drop * 0.5;
    }
    return vec4<f32>(c, 1.0);
}
