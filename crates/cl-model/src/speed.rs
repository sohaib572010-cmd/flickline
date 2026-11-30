//! Constant and curve speed (§17.10).
//!
//! Curve speed is a function `r(p)` of output progress `p ∈ [0,1]` given by a
//! monotone cubic (Fritsch–Carlson) through control points. Source offset is
//! the integral of `r` over output time; we precompute a 1024-entry
//! cumulative table for O(1) evaluation.

use cl_core::Time;
use serde::{Deserialize, Serialize};

/// A speed curve control point: `x` = output progress (0..1), `y` = rate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SpeedPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Speed {
    #[serde(rename_all = "camelCase")]
    Constant { rate: f64, preserve_pitch: bool },
    #[serde(rename_all = "camelCase")]
    Curve { points: Vec<SpeedPoint>, preset: Option<String>, preserve_pitch: bool },
}

impl Default for Speed {
    fn default() -> Self {
        Self::Constant { rate: 1.0, preserve_pitch: true }
    }
}

pub const MIN_RATE: f64 = 0.1;
pub const MAX_RATE: f64 = 100.0;
const LUT_SIZE: usize = 1024;

impl Speed {
    pub fn constant(rate: f64) -> Self {
        Self::Constant { rate: rate.clamp(MIN_RATE, MAX_RATE), preserve_pitch: true }
    }

    pub fn is_identity(&self) -> bool {
        matches!(self, Self::Constant { rate, .. } if (*rate - 1.0).abs() < 1e-9)
    }

    pub fn preserve_pitch(&self) -> bool {
        match self {
            Self::Constant { preserve_pitch, .. } | Self::Curve { preserve_pitch, .. } => *preserve_pitch,
        }
    }

    /// Mean rate over the clip: `source_duration = timeline_duration * mean_rate`.
    pub fn mean_rate(&self) -> f64 {
        match self {
            Self::Constant { rate, .. } => *rate,
            Self::Curve { points, .. } => SpeedCurve::new(points).mean(),
        }
    }

    /// Instantaneous rate at output progress `p`.
    pub fn rate_at(&self, p: f64) -> f64 {
        match self {
            Self::Constant { rate, .. } => *rate,
            Self::Curve { points, .. } => SpeedCurve::new(points).rate(p),
        }
    }

    /// Source offset (from `source_in`) consumed after `t` of output time in a
    /// clip of output duration `dur`.
    pub fn source_offset(&self, t: Time, dur: Time) -> Time {
        match self {
            Self::Constant { rate, .. } => t.scale_f64(*rate),
            Self::Curve { points, .. } => {
                if dur <= Time::ZERO {
                    return Time::ZERO;
                }
                let p = (t.0 as f64 / dur.0 as f64).clamp(0.0, 1.0);
                let integral = SpeedCurve::new(points).integral(p);
                Time((integral * dur.0 as f64).round() as i64)
            }
        }
    }
}

/// Evaluated curve with a cumulative-integral lookup table.
#[derive(Debug, Clone)]
pub struct SpeedCurve {
    xs: Vec<f64>,
    ys: Vec<f64>,
    ms: Vec<f64>,
    cumulative: Vec<f64>,
}

impl SpeedCurve {
    pub fn new(points: &[SpeedPoint]) -> Self {
        let mut pts: Vec<(f64, f64)> =
            points.iter().map(|p| (f64::from(p.x).clamp(0.0, 1.0), f64::from(p.y).clamp(MIN_RATE, 10.0))).collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
        if pts.is_empty() {
            pts = vec![(0.0, 1.0), (1.0, 1.0)];
        }
        if pts.len() == 1 {
            let y = pts[0].1;
            pts = vec![(0.0, y), (1.0, y)];
        }
        let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
        // Interpolate in log space so 0.1x..10x feels symmetric.
        let ys: Vec<f64> = pts.iter().map(|p| p.1.ln()).collect();
        let ms = monotone_tangents(&xs, &ys);
        let mut curve = Self { xs, ys, ms, cumulative: Vec::new() };
        let mut cumulative = Vec::with_capacity(LUT_SIZE + 1);
        cumulative.push(0.0);
        let mut acc = 0.0;
        let step = 1.0 / LUT_SIZE as f64;
        for i in 0..LUT_SIZE {
            // Simpson's rule per step.
            let a = i as f64 * step;
            let b = a + step;
            acc += step / 6.0 * (curve.rate(a) + 4.0 * curve.rate(f64::midpoint(a, b)) + curve.rate(b));
            cumulative.push(acc);
        }
        curve.cumulative = cumulative;
        curve
    }

    /// Rate at progress `p`.
    pub fn rate(&self, p: f64) -> f64 {
        let p = p.clamp(0.0, 1.0);
        let n = self.xs.len();
        if p <= self.xs[0] {
            return self.ys[0].exp();
        }
        if p >= self.xs[n - 1] {
            return self.ys[n - 1].exp();
        }
        let i = self.xs.partition_point(|x| *x <= p).saturating_sub(1).min(n - 2);
        let (x0, x1) = (self.xs[i], self.xs[i + 1]);
        let h = x1 - x0;
        let t = (p - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let v = (2.0 * t3 - 3.0 * t2 + 1.0) * self.ys[i]
            + (t3 - 2.0 * t2 + t) * h * self.ms[i]
            + (-2.0 * t3 + 3.0 * t2) * self.ys[i + 1]
            + (t3 - t2) * h * self.ms[i + 1];
        v.exp().clamp(MIN_RATE, 10.0)
    }

    /// ∫₀ᵖ r(u) du.
    pub fn integral(&self, p: f64) -> f64 {
        let p = p.clamp(0.0, 1.0);
        let f = p * LUT_SIZE as f64;
        let i = (f.floor() as usize).min(LUT_SIZE - 1);
        let frac = f - i as f64;
        let a = self.cumulative.get(i).copied().unwrap_or(0.0);
        let b = self.cumulative.get(i + 1).copied().unwrap_or(a);
        a + (b - a) * frac
    }

    pub fn mean(&self) -> f64 {
        self.integral(1.0)
    }
}

fn monotone_tangents(xs: &[f64], ys: &[f64]) -> Vec<f64> {
    let n = xs.len();
    let mut d = vec![0.0; n - 1];
    for i in 0..n - 1 {
        d[i] = (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]).max(1e-12);
    }
    let mut m = vec![0.0; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { f64::midpoint(d[i - 1], d[i]) };
    }
    for i in 0..n - 1 {
        if d[i].abs() < 1e-12 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / d[i];
            let b = m[i + 1] / d[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let tau = 3.0 / s.sqrt();
                m[i] = tau * a * d[i];
                m[i + 1] = tau * b * d[i];
            }
        }
    }
    m
}

/// Built-in curve speed presets (CapCut-style names, our own point sets).
pub fn curve_preset(name: &str) -> Option<Vec<SpeedPoint>> {
    let p = |x: f32, y: f32| SpeedPoint { x, y };
    Some(match name {
        "montage" => vec![p(0.0, 1.0), p(0.2, 3.0), p(0.45, 0.4), p(0.6, 0.4), p(0.8, 3.0), p(1.0, 1.0)],
        "hero" => vec![p(0.0, 2.5), p(0.35, 2.5), p(0.5, 0.25), p(0.65, 2.5), p(1.0, 2.5)],
        "bullet" => vec![p(0.0, 3.0), p(0.3, 3.0), p(0.45, 0.2), p(0.7, 0.2), p(0.85, 3.0), p(1.0, 3.0)],
        "jumpCut" => vec![p(0.0, 1.0), p(0.3, 1.0), p(0.4, 8.0), p(0.6, 8.0), p(0.7, 1.0), p(1.0, 1.0)],
        "flashIn" => vec![p(0.0, 6.0), p(0.3, 4.0), p(0.6, 1.0), p(1.0, 1.0)],
        "flashOut" => vec![p(0.0, 1.0), p(0.4, 1.0), p(0.7, 4.0), p(1.0, 6.0)],
        "custom" => vec![p(0.0, 1.0), p(0.25, 1.0), p(0.5, 1.0), p(0.75, 1.0), p(1.0, 1.0)],
        _ => return None,
    })
}

pub const CURVE_PRESETS: [&str; 7] = ["custom", "montage", "hero", "bullet", "jumpCut", "flashIn", "flashOut"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_offset() {
        let s = Speed::constant(2.0);
        assert_eq!(s.source_offset(Time::from_secs(3), Time::from_secs(10)), Time::from_secs(6));
        assert!(Speed::default().is_identity());
    }

    #[test]
    fn flat_curve_is_identity() {
        let pts = curve_preset("custom").unwrap_or_default();
        let c = SpeedCurve::new(&pts);
        assert!((c.mean() - 1.0).abs() < 1e-6);
        assert!((c.integral(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn curve_monotone_integral_and_bounds() {
        for name in CURVE_PRESETS {
            let pts = curve_preset(name).unwrap_or_default();
            let c = SpeedCurve::new(&pts);
            let mut last = -1.0;
            for i in 0..=100 {
                let p = f64::from(i) / 100.0;
                let r = c.rate(p);
                assert!((MIN_RATE..=10.0).contains(&r), "{name} {p} {r}");
                let v = c.integral(p);
                assert!(v >= last, "{name} integral monotone");
                last = v;
            }
            // Passes through control points.
            for sp in &pts {
                let r = c.rate(f64::from(sp.x));
                assert!((r - f64::from(sp.y)).abs() / f64::from(sp.y) < 1e-3, "{name} at {}", sp.x);
            }
        }
    }

    #[test]
    fn curve_source_offset_end_matches_mean() {
        let pts = curve_preset("montage").unwrap_or_default();
        let s = Speed::Curve { points: pts, preset: Some("montage".into()), preserve_pitch: true };
        let dur = Time::from_secs(10);
        let end = s.source_offset(dur, dur);
        let expect = (s.mean_rate() * dur.0 as f64).round() as i64;
        assert!((end.0 - expect).abs() <= 1);
    }
}
