// Retro DV — Flickline built-in effect (original work, GPL-3.0-or-later).
fn seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a; let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}
fn digit(p: vec2<f32>, n: i32) -> f32 {
    // 7-segment: bits a b c d e f g
    let masks = array<i32, 10>(0x7E, 0x30, 0x6D, 0x79, 0x33, 0x5B, 0x5F, 0x70, 0x7F, 0x7B);
    let m = masks[n];
    var d = 1e3;
    if ((m & 0x40) != 0) { d = min(d, seg(p, vec2<f32>(0.0, 1.0), vec2<f32>(0.5, 1.0))); }
    if ((m & 0x20) != 0) { d = min(d, seg(p, vec2<f32>(0.5, 1.0), vec2<f32>(0.5, 0.5))); }
    if ((m & 0x10) != 0) { d = min(d, seg(p, vec2<f32>(0.5, 0.5), vec2<f32>(0.5, 0.0))); }
    if ((m & 0x08) != 0) { d = min(d, seg(p, vec2<f32>(0.0, 0.0), vec2<f32>(0.5, 0.0))); }
    if ((m & 0x04) != 0) { d = min(d, seg(p, vec2<f32>(0.0, 0.5), vec2<f32>(0.0, 0.0))); }
    if ((m & 0x02) != 0) { d = min(d, seg(p, vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 0.5))); }
    if ((m & 0x01) != 0) { d = min(d, seg(p, vec2<f32>(0.0, 0.5), vec2<f32>(0.5, 0.5))); }
    return d;
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let k = p_intensity() / 100.0;
    var c = sample_src(uv + vec2<f32>(select(0.0, 0.0015, (u32(uv.y * fx.resolution.y) % 2u) == 0u) * k, 0.0)).rgb;
    c = mix(c, c * vec3<f32>(1.05, 1.0, 0.92) + vec3<f32>(0.02, 0.0, 0.03), k);
    // Timecode digits MM:SS in the corner (orange, 7-segment).
    let secs = i32(fx.time);
    let digits = array<i32, 4>((secs / 600) % 10, (secs / 60) % 10, (secs % 60) / 10, secs % 10);
    let cell = vec2<f32>(0.022 / fx.aspect, 0.04);
    let origin = vec2<f32>(0.70, 0.88);
    var d = 1e3;
    for (var i = 0; i < 4; i = i + 1) {
        let gap = select(0.0, cell.x * 0.8, i >= 2);
        let o = origin + vec2<f32>(f32(i) * cell.x * 1.6 + gap, 0.0);
        let p = (uv - o) / cell;
        d = min(d, digit(vec2<f32>(p.x, 1.0 - p.y), digits[i]) * cell.y);
    }
    let rec = length((uv - vec2<f32>(0.08, 0.1)) * vec2<f32>(fx.aspect, 1.0)) - 0.015;
    let blink = step(0.5, fract(fx.time));
    c = mix(c, vec3<f32>(1.0, 0.55, 0.1), (1.0 - smoothstep(0.002, 0.004, d)) * k);
    c = mix(c, vec3<f32>(1.0, 0.1, 0.1), (1.0 - smoothstep(0.0, 0.003, rec)) * blink * k);
    return vec4<f32>(c, 1.0);
}
