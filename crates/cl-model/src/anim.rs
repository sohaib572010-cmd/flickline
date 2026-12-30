//! Animatable properties, keyframes and easing.

use cl_core::{KeyframeId, Time, Vec2};
use serde::{Deserialize, Serialize};

/// Values that can be interpolated between keyframes.
pub trait Lerp: Copy {
    fn lerp(a: Self, b: Self, t: f32) -> Self;
    /// Between two keyframes that have path tangents (relative to them).
    fn along(a: Self, b: Self, out: Vec2, in_: Vec2, t: f32) -> Self {
        let _ = (out, in_);
        Self::lerp(a, b, t)
    }
}

impl Lerp for f32 {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        a + (b - a) * t
    }
}

impl Lerp for Vec2 {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        a.lerp(b, t)
    }
    fn along(a: Self, b: Self, out: Vec2, in_: Vec2, t: f32) -> Self {
        spatial(a, a + out, b + in_, b, t)
    }
}

/// A point on a cubic path by share of its length, so that speed follows the
/// timing curve and not the shape. Mirrored in `ui/src/core/props.ts`.
fn spatial(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    const N: usize = 24;
    let at = |u: f32| {
        let v = 1.0 - u;
        p0 * (v * v * v) + p1 * (3.0 * v * v * u) + p2 * (3.0 * v * u * u) + p3 * (u * u * u)
    };
    if !(0.0..=1.0).contains(&t) {
        return p0.lerp(p3, t);
    }
    let mut len = [0f32; N + 1];
    let mut last = p0;
    for i in 1..=N {
        let q = at(i as f32 / N as f32);
        len[i] = len[i - 1] + (q - last).length();
        last = q;
    }
    let want = len[N] * t;
    let i = len.partition_point(|l| *l < want).clamp(1, N);
    let step = len[i] - len[i - 1];
    let f = if step > 0.0 { (want - len[i - 1]) / step } else { 0.0 };
    at((i as f32 - 1.0 + f) / N as f32)
}

/// Easing presets (Penner family).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum EasePreset {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    InExpo,
    OutExpo,
    InOutExpo,
    InBack,
    OutBack,
    InOutBack,
    OutElastic,
    OutBounce,
}

impl EasePreset {
    /// Maps linear progress `t ∈ [0,1]` through the easing curve.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn | Self::InCubic => t * t * t,
            Self::EaseOut | Self::OutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOut | Self::InOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Self::InQuad => t * t,
            Self::OutQuad => 1.0 - (1.0 - t) * (1.0 - t),
            Self::InOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Self::InExpo => {
                if t <= 0.0 {
                    0.0
                } else {
                    2f32.powf(10.0 * t - 10.0)
                }
            }
            Self::OutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2f32.powf(-10.0 * t)
                }
            }
            Self::InOutExpo => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else if t < 0.5 {
                    2f32.powf(20.0 * t - 10.0) / 2.0
                } else {
                    (2.0 - 2f32.powf(-20.0 * t + 10.0)) / 2.0
                }
            }
            Self::InBack => {
                let c1 = 1.70158;
                (c1 + 1.0) * t * t * t - c1 * t * t
            }
            Self::OutBack => {
                let c1 = 1.70158;
                let u = t - 1.0;
                1.0 + (c1 + 1.0) * u * u * u + c1 * u * u
            }
            Self::InOutBack => {
                let c2 = 1.70158 * 1.525;
                if t < 0.5 {
                    ((2.0 * t).powi(2) * ((c2 + 1.0) * 2.0 * t - c2)) / 2.0
                } else {
                    f32::midpoint((2.0 * t - 2.0).powi(2) * ((c2 + 1.0) * (t * 2.0 - 2.0) + c2), 2.0)
                }
            }
            Self::OutElastic => {
                if t <= 0.0 || t >= 1.0 {
                    t
                } else {
                    let c4 = std::f32::consts::TAU / 3.0;
                    2f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
                }
            }
            Self::OutBounce => out_bounce(t),
        }
    }
}

fn out_bounce(t: f32) -> f32 {
    let n1 = 7.5625;
    let d1 = 2.75;
    if t < 1.0 / d1 {
        n1 * t * t
    } else if t < 2.0 / d1 {
        let u = t - 1.5 / d1;
        n1 * u * u + 0.75
    } else if t < 2.5 / d1 {
        let u = t - 2.25 / d1;
        n1 * u * u + 0.9375
    } else {
        let u = t - 2.625 / d1;
        n1 * u * u + 0.984_375
    }
}

/// Interpolation from a keyframe to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Interp {
    Hold,
    #[default]
    Linear,
    /// Cubic bezier timing curve with control points `p1 = out`, `p2 = in_`
    /// in normalized (time, value) space, like CSS `cubic-bezier`.
    Bezier {
        out: Vec2,
        #[serde(rename = "in")]
        in_: Vec2,
    },
    Ease {
        preset: EasePreset,
    },
}

impl Interp {
    /// Maps segment progress `t` to value progress.
    pub fn apply(self, t: f32) -> f32 {
        match self {
            Self::Hold => 0.0,
            Self::Linear => t,
            Self::Ease { preset } => preset.apply(t),
            Self::Bezier { out, in_ } => cubic_bezier(out.x, out.y, in_.x, in_.y, t),
        }
    }
}

/// CSS-style cubic bezier timing function solved with Newton + bisection.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let dbez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let err = bez(x1, x2, t) - x;
        if err.abs() < 1e-6 {
            return bez(y1, y2, t);
        }
        let d = dbez(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t -= err / d;
    }
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    t = x;
    for _ in 0..40 {
        let v = bez(x1, x2, t);
        if (v - x).abs() < 1e-6 {
            break;
        }
        if v < x {
            lo = t;
        } else {
            hi = t;
        }
        t = f32::midpoint(lo, hi);
    }
    bez(y1, y2, t)
}

/// A keyframe. `t` is relative to the clip start (output time).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Keyframe<T> {
    pub id: KeyframeId,
    pub t: Time,
    pub value: T,
    #[serde(default)]
    pub interp: Interp,
    /// Shape of the path before and after a position keyframe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<Tangents>,
}

/// Handles of a path point, relative to it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct Tangents {
    #[serde(rename = "in")]
    pub in_: Vec2,
    pub out: Vec2,
}

/// A property value with optional keyframes. Keyframes are sorted by `t`
/// with unique times (model invariant 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Animatable<T> {
    pub base: T,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe<T>>,
}

impl<T: Lerp> Animatable<T> {
    pub const fn constant(v: T) -> Self {
        Self { base: v, keyframes: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keyframes.is_empty()
    }

    /// Value at clip-relative time `t`.
    pub fn eval(&self, t: Time) -> T {
        let kfs = &self.keyframes;
        let Some(first) = kfs.first() else { return self.base };
        if t <= first.t {
            return first.value;
        }
        let idx = kfs.partition_point(|k| k.t <= t);
        let Some(a) = kfs.get(idx.wrapping_sub(1)) else { return first.value };
        let Some(b) = kfs.get(idx) else { return a.value };
        let span = (b.t - a.t).0 as f64;
        let p = if span > 0.0 { ((t - a.t).0 as f64 / span) as f32 } else { 1.0 };
        match a.interp {
            Interp::Hold => a.value,
            other if a.spatial.is_some() || b.spatial.is_some() => {
                let out = a.spatial.map_or(Vec2::ZERO, |s| s.out);
                let in_ = b.spatial.map_or(Vec2::ZERO, |s| s.in_);
                T::along(a.value, b.value, out, in_, other.apply(p))
            }
            other => T::lerp(a.value, b.value, other.apply(p)),
        }
    }

    /// Inserts or updates the keyframe at time `t`.
    pub fn set_keyframe(&mut self, t: Time, value: T, interp: Interp) -> KeyframeId {
        match self.keyframes.binary_search_by(|k| k.t.cmp(&t)) {
            Ok(i) => {
                let k = &mut self.keyframes[i];
                k.value = value;
                k.interp = interp;
                k.id
            }
            Err(i) => {
                let id = KeyframeId::new();
                self.keyframes.insert(i, Keyframe { id, t, value, interp, spatial: None });
                id
            }
        }
    }

    /// Sets the value "CapCut style": when animated, writes a keyframe at `t`,
    /// otherwise changes the base value.
    pub fn set_value_at(&mut self, t: Time, value: T) {
        if self.is_animated() {
            self.set_keyframe(t, value, Interp::Linear);
        } else {
            self.base = value;
        }
    }

    pub fn remove_keyframe(&mut self, id: KeyframeId) -> bool {
        let before = self.keyframes.len();
        self.keyframes.retain(|k| k.id != id);
        if self.keyframes.is_empty() && before > 0 {
            // Keep the last removed value semantics simple: base unchanged.
        }
        self.keyframes.len() != before
    }

    /// Shifts all keyframe times by `delta` (e.g. after a start trim).
    pub fn shift(&mut self, delta: Time) {
        for k in &mut self.keyframes {
            k.t += delta;
        }
    }

    /// Scales keyframe times (e.g. after a speed change).
    pub fn scale_times(&mut self, k: f64) {
        for kf in &mut self.keyframes {
            kf.t = kf.t.scale_f64(k);
        }
        self.dedup();
    }

    fn dedup(&mut self) {
        self.keyframes.sort_by_key(|k| k.t);
        self.keyframes.dedup_by_key(|k| k.t);
    }

    /// True if keyframes are strictly increasing in time.
    pub fn is_sorted_unique(&self) -> bool {
        self.keyframes.windows(2).all(|w| w[0].t < w[1].t)
    }
}

impl Animatable<Vec2> {
    /// Direction of the movement around `t` (not normalized), zero at rest.
    pub fn direction(&self, t: Time) -> Vec2 {
        let (Some(first), Some(last)) = (self.keyframes.first(), self.keyframes.last()) else { return Vec2::ZERO };
        let d = Time(((last.t - first.t).0 / 1000).clamp(1, 7_056_000));
        let t = t.clamp_to(first.t, last.t);
        self.eval((t + d).min(last.t)) - self.eval((t - d).max(first.t))
    }
}

/// Splits a cubic at `t`.
fn halve<P>(p: [P; 4], t: f32) -> ([P; 4], [P; 4])
where
    P: Copy + std::ops::Add<Output = P> + std::ops::Sub<Output = P> + std::ops::Mul<f32, Output = P>,
{
    let l = |a: P, b: P| a + (b - a) * t;
    let (a, b, c) = (l(p[0], p[1]), l(p[1], p[2]), l(p[2], p[3]));
    let (d, e) = (l(a, b), l(b, c));
    let m = l(d, e);
    ([p[0], a, d, m], [m, e, c, p[3]])
}

impl Interp {
    /// The curve as control points, if it is a single cubic.
    fn handles(self) -> Option<(Vec2, Vec2)> {
        let v = Vec2::new;
        Some(match self {
            Self::Bezier { out, in_ } => (out, in_),
            Self::Linear => (v(1.0 / 3.0, 1.0 / 3.0), v(2.0 / 3.0, 2.0 / 3.0)),
            Self::Ease { preset } => match preset {
                EasePreset::Linear => (v(1.0 / 3.0, 1.0 / 3.0), v(2.0 / 3.0, 2.0 / 3.0)),
                EasePreset::EaseIn | EasePreset::InCubic => (v(1.0 / 3.0, 0.0), v(2.0 / 3.0, 0.0)),
                EasePreset::EaseOut | EasePreset::OutCubic => (v(1.0 / 3.0, 1.0), v(2.0 / 3.0, 1.0)),
                EasePreset::InQuad => (v(1.0 / 3.0, 0.0), v(2.0 / 3.0, 1.0 / 3.0)),
                EasePreset::OutQuad => (v(1.0 / 3.0, 2.0 / 3.0), v(2.0 / 3.0, 1.0)),
                EasePreset::InBack => (v(1.0 / 3.0, 0.0), v(2.0 / 3.0, -1.70158 / 3.0)),
                EasePreset::OutBack => (v(1.0 / 3.0, 1.0 + 1.70158 / 3.0), v(2.0 / 3.0, 1.0)),
                _ => return None,
            },
            Self::Hold => return None,
        })
    }

    /// The parts of the curve before and after `t`, each running 0..1 again.
    /// Curves made of several pieces are shared out approximately.
    pub fn split(self, t: f32) -> (Self, Self) {
        if matches!(self, Self::Hold | Self::Linear) {
            return (self, self);
        }
        let fit = |from: f32, to: f32| {
            // Tangents at the ends give the closest single cubic.
            let (y0, y1) = (self.apply(from), self.apply(to));
            let (dx, dy) = (to - from, y1 - y0);
            if dy.abs() < 1e-5 || dx < 1e-5 {
                return Self::Linear;
            }
            let e = dx * 0.01;
            let slope = |a: f32, b: f32| (self.apply(b) - self.apply(a)) / (b - a) * dx / dy;
            Self::Bezier {
                out: Vec2::new(1.0 / 3.0, slope(from, from + e) / 3.0),
                in_: Vec2::new(2.0 / 3.0, 1.0 - slope(to - e, to) / 3.0),
            }
        };
        let Some((out, in_)) = self.handles() else { return (fit(0.0, t), fit(t, 1.0)) };
        let p =
            [Vec2::ZERO, Vec2::new(out.x.clamp(0.0, 1.0), out.y), Vec2::new(in_.x.clamp(0.0, 1.0), in_.y), Vec2::ONE];
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..32 {
            let m = f32::midpoint(lo, hi);
            if halve(p, m).0[3].x < t { lo = m } else { hi = m }
        }
        let (a, b) = halve(p, f32::midpoint(lo, hi));
        let norm = |c: [Vec2; 4]| {
            let d = c[3] - c[0];
            if d.x.abs() < 1e-5 || d.y.abs() < 1e-5 {
                return Self::Linear;
            }
            let q = |v: Vec2| Vec2::new((v.x - c[0].x) / d.x, (v.y - c[0].y) / d.y);
            Self::Bezier { out: q(c[1]), in_: q(c[2]) }
        };
        (norm(a), norm(b))
    }
}

impl<T: Lerp> Animatable<T> {
    /// Adds a keyframe at `t` without changing how the value moves.
    pub fn insert_on_curve(&mut self, t: Time) {
        let value = self.eval(t);
        let i = self.keyframes.partition_point(|k| k.t < t);
        if self.keyframes.get(i).is_some_and(|k| k.t == t) {
            return;
        }
        let interp = match (i.checked_sub(1).map(|a| self.keyframes[a]), self.keyframes.get(i).copied()) {
            (Some(a), Some(b)) => {
                let p = ((t - a.t).0 as f64 / (b.t - a.t).0 as f64) as f32;
                let (left, right) = a.interp.split(p);
                self.keyframes[i - 1].interp = left;
                right
            }
            _ => Interp::Linear,
        };
        self.keyframes.insert(i, Keyframe { id: KeyframeId::new(), t, value, interp, spatial: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_a_curve_keeps_its_shape() {
        for i in [
            Interp::Linear,
            Interp::Hold,
            Interp::Bezier { out: Vec2::new(0.42, 0.0), in_: Vec2::new(0.58, 1.0) },
            Interp::Ease { preset: EasePreset::EaseOut },
            Interp::Ease { preset: EasePreset::InBack },
        ] {
            let mut a = Animatable::constant(0.0f32);
            a.set_keyframe(Time(0), 0.0, i);
            a.set_keyframe(Time(1000), 10.0, Interp::Linear);
            let mut b = a.clone();
            b.insert_on_curve(Time(300));
            for t in (0..=1000).step_by(50) {
                assert!((a.eval(Time(t)) - b.eval(Time(t))).abs() < 0.05, "{i:?} at {t}");
            }
        }
    }

    #[test]
    fn curved_paths_start_and_end_on_their_points() {
        let mut a = Animatable::constant(Vec2::ZERO);
        a.set_keyframe(Time(0), Vec2::ZERO, Interp::Linear);
        a.set_keyframe(Time(100), Vec2::new(1.0, 0.0), Interp::Linear);
        a.keyframes[0].spatial = Some(Tangents { in_: Vec2::ZERO, out: Vec2::new(0.0, 0.5) });
        a.keyframes[1].spatial = Some(Tangents { in_: Vec2::new(0.0, 0.5), out: Vec2::ZERO });
        assert!((a.eval(Time(100)) - Vec2::new(1.0, 0.0)).length() < 1e-5);
        let mid = a.eval(Time(50));
        assert!((mid.x - 0.5).abs() < 1e-3 && mid.y > 0.3, "{mid:?}");
        assert!(a.direction(Time(50)).x > 0.0 && a.direction(Time(0)).y > 0.0);
    }

    #[test]
    fn eval_linear_hold() {
        let mut a = Animatable::constant(0.0_f32);
        assert_eq!(a.eval(Time(5)), 0.0);
        a.set_keyframe(Time(0), 0.0, Interp::Linear);
        a.set_keyframe(Time(100), 10.0, Interp::Hold);
        a.set_keyframe(Time(200), 20.0, Interp::Linear);
        assert_eq!(a.eval(Time(-5)), 0.0);
        assert!((a.eval(Time(50)) - 5.0).abs() < 1e-5);
        assert_eq!(a.eval(Time(150)), 10.0);
        assert_eq!(a.eval(Time(500)), 20.0);
        assert!(a.is_sorted_unique());
    }

    #[test]
    fn set_value_at_updates_or_base() {
        let mut a = Animatable::constant(1.0_f32);
        a.set_value_at(Time(10), 2.0);
        assert_eq!(a.base, 2.0);
        a.set_keyframe(Time(0), 0.0, Interp::Linear);
        a.set_value_at(Time(10), 3.0);
        assert_eq!(a.keyframes.len(), 2);
        assert_eq!(a.eval(Time(10)), 3.0);
        let id = a.keyframes[1].id;
        assert!(a.remove_keyframe(id));
        assert!(!a.remove_keyframe(id));
    }

    #[test]
    fn easing_endpoints() {
        use EasePreset::*;
        for e in [
            Linear, EaseIn, EaseOut, EaseInOut, InQuad, OutQuad, InOutQuad, InCubic, OutCubic, InOutCubic, InExpo,
            OutExpo, InOutExpo, InBack, OutBack, InOutBack, OutElastic, OutBounce,
        ] {
            assert!(e.apply(0.0).abs() < 1e-3, "{e:?}");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-3, "{e:?}");
        }
    }

    #[test]
    fn bezier_matches_linear() {
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            assert!((cubic_bezier(1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0, x) - x).abs() < 1e-3);
        }
        // ease-in-out is symmetric
        let v = cubic_bezier(0.42, 0.0, 0.58, 1.0, 0.5);
        assert!((v - 0.5).abs() < 1e-3);
    }
}
