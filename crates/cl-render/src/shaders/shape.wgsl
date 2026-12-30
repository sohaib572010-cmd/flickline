// Shapes and gradients. Sizes in texture pixels.
#include "common.wgsl"

struct ShapeU {
    size: vec2<f32>,
    // Without the outline.
    box: vec2<f32>,
    kind: u32,
    points: u32,
    corner: f32,
    inner: f32,
    stroke: f32,
    // 0 none, 1 solid, 2 linear, 3 radial
    fill: u32,
    angle: f32,
    stops: u32,
    stroke_color: vec4<f32>,
    // Straight display colors and their places.
    colors: array<vec4<f32>, 8>,
    places: array<vec4<f32>, 2>,
};

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: ShapeU;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    return fullscreen(i);
}

fn sd_polygon(p0: vec2<f32>, r: f32, n: f32) -> f32 {
    let an = 3.14159265 / n;
    let a = atan2(p0.x, -p0.y);
    // A corner on top: the middle of a side is half a step further.
    let bn = (fract(a / (2.0 * an)) - 0.5) * 2.0 * an;
    let p = length(p0) * vec2<f32>(cos(bn), abs(sin(bn)));
    let q = p - r * vec2<f32>(cos(an), sin(an));
    let e = vec2<f32>(q.x, q.y + clamp(-q.y, 0.0, r * sin(an)));
    return length(e) * sign(q.x);
}

fn sd_star(p0: vec2<f32>, r: f32, n: f32, inner: f32) -> f32 {
    let an = 3.14159265 / n;
    let a = atan2(p0.x, -p0.y);
    let bn = (fract(a / (2.0 * an) + 0.5) - 0.5) * 2.0 * an;
    let p = length(p0) * vec2<f32>(cos(bn), abs(sin(bn)));
    // From the tip (r, 0) to the notch.
    let tip = vec2<f32>(r, 0.0);
    let notch = r * inner * vec2<f32>(cos(an), sin(an));
    let e = notch - tip;
    let w = p - tip;
    let q = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
    return length(q) * sign(e.x * w.y - e.y * w.x) * -1.0;
}

fn sd_triangle(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = vec2<f32>(abs(p.x), p.y + b.y);
    let e = vec2<f32>(b.x, 2.0 * b.y);
    let side = q - e * clamp(dot(q, e) / dot(e, e), 0.0, 1.0);
    let base = q - vec2<f32>(clamp(q.x, 0.0, b.x), 2.0 * b.y);
    let d = min(dot(side, side), dot(base, base));
    let inside = q.y < 2.0 * b.y && e.x * q.y - e.y * q.x > 0.0;
    return select(sqrt(d), -sqrt(d), inside);
}

fn sd_arrow(p: vec2<f32>, b: vec2<f32>, inner: f32) -> f32 {
    let head = min(2.0 * b.x, b.y * 2.0 * (0.5 + inner));
    let shaft = sd_round_box(p - vec2<f32>(-head * 0.5, 0.0), vec2<f32>(max(b.x - head * 0.5, 0.0), b.y * 0.35), 0.0);
    // The triangle points up; turn it to the right.
    let q = p - vec2<f32>(b.x - head * 0.5, 0.0);
    let tip = sd_triangle(vec2<f32>(q.y, -q.x), vec2<f32>(b.y, head * 0.5));
    return min(shaft, tip);
}

fn distance_to(p: vec2<f32>) -> f32 {
    let b = u.box * 0.5;
    let r = clamp(u.corner, 0.0, 1.0) * min(b.x, b.y);
    // Regular shapes are drawn round and stretched into the box.
    let s = min(b.x, b.y);
    let k = b / s;
    let n = f32(max(u.points, 3u));
    switch u.kind {
        case 0u: { return sd_round_box(p, b, r); }
        case 1u: { return sd_ellipse(p, b); }
        case 2u: { return sd_triangle(p, b - r) - r; }
        case 3u: { return sd_polygon(p / k, s - r, n) - r; }
        case 4u: { return sd_star(p / k, s - r, n, clamp(u.inner, 0.05, 0.95)) - r; }
        case 5u: { return sd_heart(p / (b * 2.0) * vec2<f32>(1.2072, 1.1036) - vec2<f32>(0.0, 0.0518)) * s * 1.7; }
        case 6u: { return sd_round_box(p, vec2<f32>(b.x, b.y * 0.2), b.y * 0.2 * clamp(u.corner, 0.0, 1.0)); }
        case 7u: { return sd_arrow(p, b, u.inner); }
        default: { return -1e6; }
    }
}

fn stop_at(i: u32) -> f32 {
    return u.places[i / 4u][i % 4u];
}

fn paint(p: vec2<f32>) -> vec4<f32> {
    if (u.fill <= 1u) { return u.colors[0]; }
    let q = p / u.box;
    var t: f32;
    if (u.fill == 3u) {
        t = length(q) * 2.0;
    } else {
        let d = vec2<f32>(cos(u.angle), sin(u.angle));
        t = dot(q, d) / (abs(d.x) + abs(d.y)) + 0.5;
    }
    var c = u.colors[0];
    for (var i = 1u; i < u.stops; i = i + 1u) {
        let a = stop_at(i - 1u);
        let b = stop_at(i);
        c = mix(c, u.colors[i], clamp((t - a) / max(b - a, 1e-5), 0.0, 1.0));
    }
    return c;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = (in.uv - 0.5) * u.size;
    let d = distance_to(p);
    let cover = clamp(0.5 - d, 0.0, 1.0);
    var c = vec4<f32>(0.0);
    if (u.fill != 0u) {
        c = from_display(paint(p)) * cover;
    }
    if (u.stroke > 0.0) {
        // Centered on the edge.
        let s = clamp(u.stroke * 0.5 + 0.5 - abs(d), 0.0, 1.0);
        let sc = from_display(u.stroke_color) * s;
        c = sc + c * (1.0 - sc.a);
    }
    return c;
}
