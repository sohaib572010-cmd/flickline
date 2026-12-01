// Bulge / Pinch — Flickline built-in effect (original work, GPL-3.0-or-later).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = vec2<f32>(fx.aspect, 1.0);
    let d = (uv - 0.5) * a;
    let r = length(d);
    let R = p_radius() / 100.0 * 0.6 + 0.05;
    var q = d;
    if (r < R) {
        let p = r / R;
        let k = p_amount() / 100.0;
        q = d * mix(1.0, pow(p, 0.5 + 0.5 * (1.0 - k)) / max(p, 1e-4) * select(1.0, p, k < 0.0), abs(k));
    }
    return sample_src(q / a + 0.5);
}
