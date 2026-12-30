//! DSP building blocks: biquads, delay lines, Freeverb, limiter.

use std::f32::consts::PI;

/// RBJ biquad (direct form I, per channel state).
#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn from(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, ..Default::default() }
    }

    pub fn lowpass(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * PI * f / rate;
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        Self::from((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }

    pub fn highpass(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * PI * f / rate;
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        Self::from(f32::midpoint(1.0, c), -(1.0 + c), f32::midpoint(1.0, c), 1.0 + a, -2.0 * c, 1.0 - a)
    }

    /// Boost or cut around `f`.
    pub fn peaking(rate: f32, f: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.01 {
            return Self::identity();
        }
        let w = 2.0 * PI * f / rate;
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        let g = 10f32.powf(gain_db / 40.0);
        Self::from(1.0 + a * g, -2.0 * c, 1.0 - a * g, 1.0 + a / g, -2.0 * c, 1.0 - a / g)
    }

    pub fn identity() -> Self {
        Self { b0: 1.0, ..Self::default() }
    }

    pub fn is_identity(&self) -> bool {
        let still = [self.y1, self.y2].iter().all(|v| v.abs() < 1e-9);
        still && [self.b1, self.b2, self.a1, self.a2].iter().all(|v| *v == 0.0) && (self.b0 - 1.0).abs() < f32::EPSILON
    }

    /// Takes the shape of `other`, keeping what is in the filter.
    pub fn retune(&mut self, other: &Self) {
        let (x1, x2, y1, y2) = (self.x1, self.x2, self.y1, self.y2);
        *self = Self { x1, x2, y1, y2, ..*other };
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Fixed-length circular delay line.
#[derive(Debug, Clone)]
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }

    /// Returns the sample written `len` samples ago and writes `x`.
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.buf[self.pos];
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
        y
    }

    /// Fractional read `d` samples back (d < len).
    pub fn read_frac(&self, d: f32) -> f32 {
        let n = self.buf.len();
        let d = d.clamp(1.0, (n - 1) as f32);
        let i = d.floor() as usize;
        let f = d - i as f32;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        a + (b - a) * f
    }

    /// The sample the next `tick` will return (written `len` samples ago).
    pub fn peek_oldest(&self) -> f32 {
        self.buf[self.pos]
    }

    pub fn push(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }
}

#[derive(Debug, Clone)]
struct Comb {
    d: Delay,
    filt: f32,
    fb: f32,
    damp: f32,
}

impl Comb {
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.d.buf[self.d.pos];
        self.filt = y * (1.0 - self.damp) + self.filt * self.damp;
        self.d.buf[self.d.pos] = x + self.filt * self.fb;
        self.d.pos = (self.d.pos + 1) % self.d.buf.len();
        y
    }
}

#[derive(Debug, Clone)]
struct Allpass {
    d: Delay,
}

impl Allpass {
    fn tick(&mut self, x: f32) -> f32 {
        let b = self.d.buf[self.d.pos];
        let y = -x + b;
        self.d.buf[self.d.pos] = x + b * 0.5;
        self.d.pos = (self.d.pos + 1) % self.d.buf.len();
        y
    }
}

/// Freeverb (Jezar) mono-in stereo-out reverb.
#[derive(Debug, Clone)]
pub struct Freeverb {
    combs: [Vec<Comb>; 2],
    alls: [Vec<Allpass>; 2],
    pub wet: f32,
}

impl Freeverb {
    pub fn new(rate: f32, room: f32, damp: f32, wet: f32) -> Self {
        let k = rate / 44_100.0;
        let comb_t = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        let all_t = [556, 441, 341, 225];
        let mk = |spread: usize| {
            (
                comb_t
                    .iter()
                    .map(|t| Comb {
                        d: Delay::new(((t + spread) as f32 * k) as usize),
                        filt: 0.0,
                        fb: 0.7 + room.clamp(0.0, 1.0) * 0.28,
                        damp: damp.clamp(0.0, 1.0) * 0.4,
                    })
                    .collect(),
                all_t.iter().map(|t| Allpass { d: Delay::new(((t + spread) as f32 * k) as usize) }).collect(),
            )
        };
        let (c0, a0) = mk(0);
        let (c1, a1) = mk(23);
        Self { combs: [c0, c1], alls: [a0, a1], wet }
    }

    pub fn set(&mut self, room: f32, damp: f32, wet: f32) {
        self.wet = wet;
        for c in self.combs.iter_mut().flatten() {
            c.fb = 0.7 + room.clamp(0.0, 1.0) * 0.28;
            c.damp = damp.clamp(0.0, 1.0) * 0.4;
        }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let input = (l + r) * 0.015;
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let mut s = 0.0;
            for c in &mut self.combs[ch] {
                s += c.tick(input);
            }
            for a in &mut self.alls[ch] {
                s = a.tick(s);
            }
            out[ch] = s;
        }
        (l * (1.0 - self.wet * 0.5) + out[0] * self.wet * 3.0, r * (1.0 - self.wet * 0.5) + out[1] * self.wet * 3.0)
    }
}

/// Look-ahead-free peak limiter with fast attack / slow release.
#[derive(Debug, Clone)]
pub struct Limiter {
    gain: f32,
    ceiling: f32,
    release: f32,
}

impl Limiter {
    pub fn new(ceiling_db: f32, rate: f32) -> Self {
        Self { gain: 1.0, ceiling: 10f32.powf(ceiling_db / 20.0), release: (-1.0 / (0.15 * rate)).exp() }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let target = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
        if target < self.gain {
            self.gain = target;
        } else {
            self.gain = target + (self.gain - target) * self.release;
        }
        (l * self.gain, r * self.gain)
    }
}

/// Equal-power fade gain for position `p` in 0..1 (fade-in).
pub fn equal_power(p: f32) -> f32 {
    (p.clamp(0.0, 1.0) * PI * 0.5).sin()
}

/// Constant-power pan gains for `pan` in -1..1.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI * 0.25;
    (a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn filters_attenuate() {
        let rate = 48_000.0;
        let tone = |f: f32| -> Vec<f32> { (0..4800).map(|i| (2.0 * PI * f * i as f32 / rate).sin()).collect() };
        let mut lp = Biquad::lowpass(rate, 500.0, 0.707);
        let hi: Vec<f32> = tone(8000.0).iter().map(|x| lp.process(*x)).collect();
        assert!(rms(&hi[480..]) < 0.02);
        let mut hp = Biquad::highpass(rate, 2000.0, 0.707);
        let lo: Vec<f32> = tone(100.0).iter().map(|x| hp.process(*x)).collect();
        assert!(rms(&lo[480..]) < 0.02);
    }

    #[test]
    fn limiter_caps_peaks() {
        let mut l = Limiter::new(-1.0, 48_000.0);
        let ceiling = 10f32.powf(-1.0 / 20.0);
        for i in 0..10_000 {
            let x = 3.0 * (i as f32 * 0.05).sin();
            let (a, b) = l.process(x, -x);
            assert!(a.abs() <= ceiling + 1e-4 && b.abs() <= ceiling + 1e-4);
        }
    }

    #[test]
    fn fades_and_pan() {
        assert_eq!(equal_power(0.0), 0.0);
        assert!((equal_power(1.0) - 1.0).abs() < 1e-6);
        // Equal power: g(p)^2 + g(1-p)^2 = 1.
        let p = 0.3;
        assert!((equal_power(p).powi(2) + equal_power(1.0 - p).powi(2) - 1.0).abs() < 1e-5);
        let (l, r) = pan_gains(0.0);
        assert!((l - 1.0).abs() < 1e-5 && (r - 1.0).abs() < 1e-5);
        let (l, r) = pan_gains(1.0);
        assert!(l.abs() < 1e-5 && (r - std::f32::consts::SQRT_2).abs() < 1e-5);
    }

    #[test]
    fn reverb_tail() {
        let mut v = Freeverb::new(48_000.0, 0.8, 0.5, 0.5);
        let _ = v.process(1.0, 1.0);
        let tail: f32 = (0..48_000).map(|_| v.process(0.0, 0.0).0.abs()).sum();
        assert!(tail > 0.1);
    }
}
