//! Shapes behind a text, described by signed distances so fill, outline and
//! anti-aliasing come from one number.

use super::layout::TextInput;
use cl_core::Color;

enum Part {
    Rounded { cx: f32, cy: f32, hx: f32, hy: f32, r: f32 },
    Disc { cx: f32, cy: f32, r: f32 },
    Polygon(Vec<(f32, f32)>),
}

/// A shape around a content box centered at the origin.
pub(super) struct Bubble {
    parts: Vec<Part>,
    pub fill: Color,
    pub stroke: Color,
    /// Outline width, drawn inside the edge.
    pub stroke_w: f32,
    /// Half extents.
    pub reach: (f32, f32),
}

pub(super) fn rounded_rect(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let r = r.min(hx).min(hy).max(0.0);
    let (qx, qy) = (x.abs() - hx + r, y.abs() - hy + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn polygon(p: &[(f32, f32)], x: f32, y: f32) -> f32 {
    let mut d = f32::MAX;
    let mut inside = false;
    let mut j = p.len() - 1;
    for i in 0..p.len() {
        let ((ax, ay), (bx, by)) = (p[i], p[j]);
        let (ex, ey) = (bx - ax, by - ay);
        let (wx, wy) = (x - ax, y - ay);
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-9)).clamp(0.0, 1.0);
        let (dx, dy) = (wx - ex * t, wy - ey * t);
        d = d.min(dx * dx + dy * dy);
        if (ay > y) != (by > y) && x < ex * (y - ay) / ey + ax {
            inside = !inside;
        }
        j = i;
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}

impl Bubble {
    /// `hx`, `hy`: half the content box; `u`: output pixels per reference pixel.
    pub fn new(input: &TextInput<'_>, hx: f32, hy: f32, u: f32) -> Option<Self> {
        let id = input.bubble?;
        let st = &input.bubble_style;
        let pad = st.padding.clamp(0.0, 1000.0) * u;
        let (hx, hy) = (hx + pad, hy + pad * 0.7);
        let small = hx.min(hy);
        let rect = |r: f32| Part::Rounded { cx: 0.0, cy: 0.0, hx, hy, r };
        let mut fill = st.fill;
        let mut stroke_w = st.stroke_width.clamp(0.0, 200.0) * u;
        let mut reach = (hx, hy);
        let parts = match id {
            "rounded" => vec![rect((small * 0.4).min(48.0 * u))],
            "pill" => {
                let hx = hx + hy * 0.3;
                reach.0 = hx;
                vec![Part::Rounded { cx: 0.0, cy: 0.0, hx, hy, r: hy }]
            }
            "speech" | "speechLeft" => {
                let s = if id == "speech" { 1.0 } else { -1.0 };
                let tail = (small * 0.7).min(90.0 * u);
                reach.1 = hy + tail;
                let root = s * hx * 0.35;
                let half = (tail * 0.45).min(hx * 0.3);
                let tip = (root + s * tail * 0.6, hy + tail);
                vec![
                    rect((small * 0.5).min(60.0 * u)),
                    Part::Polygon(vec![(root - half, hy - small * 0.6), (root + half, hy - small * 0.6), tip]),
                ]
            }
            "thought" => {
                let r = small * 0.9;
                let mut v = vec![rect(r)];
                // A cloud: discs along the edge.
                let nx = (hx * 2.0 / (r * 0.95)).ceil().clamp(2.0, 24.0) as i32;
                for i in 0..=nx {
                    let x = -hx + r * 0.6 + (hx - r * 0.6) * 2.0 * i as f32 / nx as f32;
                    let k = if i % 2 == 0 { 0.52 } else { 0.66 };
                    v.push(Part::Disc { cx: x, cy: -hy + r * 0.25, r: r * k });
                    v.push(Part::Disc { cx: x, cy: hy - r * 0.25, r: r * k });
                }
                v.push(Part::Disc { cx: -hx, cy: 0.0, r: r * 0.7 });
                v.push(Part::Disc { cx: hx, cy: 0.0, r: r * 0.7 });
                let (cx, cy) = (hx * 0.45, hy + r * 0.72);
                v.push(Part::Disc { cx, cy, r: r * 0.26 });
                v.push(Part::Disc { cx: cx + r * 0.5, cy: cy + r * 0.45, r: r * 0.15 });
                reach = (hx + r * 0.7, (cy + r * 0.6).max(hy + r * 0.45));
                v
            }
            "burst" => {
                let n = 18;
                let (ox, oy) = (hx * 1.45 + small * 0.3, hy * 1.45 + small * 0.5);
                reach = (ox, oy);
                let pts = (0..n * 2)
                    .map(|i| {
                        let a = std::f32::consts::PI * i as f32 / n as f32;
                        // Uneven spikes look hand-drawn.
                        let k = if i % 2 == 1 { 0.76 } else { 1.0 - 0.07 * ((i * 7 % 5) as f32 / 4.0) };
                        (a.cos() * ox * k, a.sin() * oy * k)
                    })
                    .collect();
                vec![Part::Polygon(pts)]
            }
            "banner" => {
                let e = hy * 0.9;
                reach.0 = hx + e;
                vec![Part::Polygon(vec![
                    (-hx - e, -hy),
                    (hx + e, -hy),
                    (hx + e * 0.45, 0.0),
                    (hx + e, hy),
                    (-hx - e, hy),
                    (-hx - e * 0.45, 0.0),
                ])]
            }
            "tag" => {
                reach.0 = hx + hy;
                vec![Part::Polygon(vec![(-hx, -hy), (hx, -hy), (hx + hy, 0.0), (hx, hy), (-hx, hy)])]
            }
            "hexagon" => {
                let e = hy * 0.6;
                reach.0 = hx + e;
                vec![Part::Polygon(vec![(-hx, -hy), (hx, -hy), (hx + e, 0.0), (hx, hy), (-hx, hy), (-hx - e, 0.0)])]
            }
            "circle" => {
                let (ox, oy) = (hx * 1.3, hy * 1.5);
                reach = (ox, oy);
                let pts = (0..96)
                    .map(|i| {
                        let (s, c) = (std::f32::consts::TAU * i as f32 / 96.0).sin_cos();
                        (c * ox, s * oy)
                    })
                    .collect();
                vec![Part::Polygon(pts)]
            }
            "underline" => {
                let t = st.stroke_width.max(2.0) * u;
                (fill, stroke_w) = (st.stroke, 0.0);
                reach.1 = hy + t;
                vec![Part::Rounded { cx: 0.0, cy: hy, hx, hy: t, r: t }]
            }
            "brackets" => {
                let t = st.stroke_width.max(2.0) * u * 0.75;
                (fill, stroke_w) = (st.stroke, 0.0);
                reach = (hx + t, hy + t);
                let arm = (small * 0.45).max(t);
                [-1.0f32, 1.0]
                    .into_iter()
                    .flat_map(|s| {
                        [
                            Part::Rounded { cx: s * hx, cy: 0.0, hx: t, hy: hy + t, r: 0.0 },
                            Part::Rounded { cx: s * (hx - arm * 0.5), cy: -hy, hx: arm * 0.5 + t, hy: t, r: 0.0 },
                            Part::Rounded { cx: s * (hx - arm * 0.5), cy: hy, hx: arm * 0.5 + t, hy: t, r: 0.0 },
                        ]
                    })
                    .collect()
            }
            _ => return None,
        };
        Some(Self { parts, fill, stroke: st.stroke, stroke_w, reach })
    }

    /// Coverage of (outline, fill) at a point relative to the center.
    pub fn coverage(&self, x: f32, y: f32) -> (f32, f32) {
        let mut d = f32::MAX;
        for p in &self.parts {
            d = d.min(match p {
                Part::Rounded { cx, cy, hx, hy, r } => rounded_rect(x - cx, y - cy, *hx, *hy, *r),
                Part::Disc { cx, cy, r } => (x - cx).hypot(y - cy) - r,
                Part::Polygon(v) => polygon(v, x, y),
            });
        }
        let all = (0.5 - d).clamp(0.0, 1.0);
        if self.stroke_w <= 0.0 {
            return (0.0, all);
        }
        let inner = (0.5 - d - self.stroke_w).clamp(0.0, 1.0);
        (all - inner, inner)
    }
}
