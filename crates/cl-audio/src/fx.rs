//! Audio effect chains for clips and tracks.
//!
//! A [`Chain`] processes interleaved stereo sample by sample, so its output
//! does not depend on the block size, and allocates only when it is built.

use crate::db_to_gain;
use crate::dsp::{Biquad, Delay, Freeverb};
use cl_model::{AudioFx, AudioFxKind};

/// Per-sample smoothing factor for a time constant in ms.
fn coef(ms: f32, rate: f32) -> f32 {
    (-1.0 / (ms.max(0.05) * 0.001 * rate)).exp()
}

fn level_db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// Two crossfaded read heads on a delay line. For clips, whose audio is
/// processed ahead of time, [`crate::stretch::pitch_shift`] sounds better.
#[derive(Debug, Clone)]
struct Shifter {
    lines: [Delay; 2],
    phase: f32,
}

const GRAIN: f32 = 2400.0;

impl Shifter {
    fn new() -> Self {
        Self { lines: [Delay::new(GRAIN as usize + 8), Delay::new(GRAIN as usize + 8)], phase: 0.0 }
    }

    fn process(&mut self, f: &mut [f32; 2], factor: f32) {
        let p = self.phase;
        let q = (p + 0.5).fract();
        let w = (p * std::f32::consts::PI).sin().powi(2);
        for (line, x) in self.lines.iter_mut().zip(f.iter_mut()) {
            line.push(*x);
            *x = line.read_frac(2.0 + p * GRAIN) * w + line.read_frac(2.0 + q * GRAIN) * (1.0 - w);
        }
        self.phase = (p + (1.0 - factor) / GRAIN).rem_euclid(1.0);
    }
}

#[derive(Debug, Clone)]
enum Unit {
    Eq {
        filters: Vec<[Biquad; 2]>,
    },
    /// Compressor, limiter and gate: a smoothed gain in dB.
    Dynamics {
        gain: f32,
        env: f32,
    },
    /// Low and high part of a crossover, two filters each per channel.
    DeEsser {
        split: Box<[[[Biquad; 2]; 2]; 2]>,
        gain: f32,
    },
    Reverb(Box<Freeverb>),
    Delay {
        lines: [Delay; 2],
    },
    Pitch(Shifter),
}

fn eq_filters(low_cut: f32, bands: &[cl_model::EqBand; 4], high_cut: f32, rate: f32) -> Vec<Biquad> {
    let top = rate * 0.49;
    // Always the same number of filters, so state survives a parameter change.
    let mut out = Vec::with_capacity(6);
    out.push(if low_cut > 0.0 { Biquad::highpass(rate, low_cut.clamp(10.0, top), 0.707) } else { Biquad::identity() });
    for b in bands {
        out.push(Biquad::peaking(rate, b.frequency.clamp(10.0, top), b.q.clamp(0.1, 18.0), b.gain.clamp(-30.0, 30.0)));
    }
    out.push(if high_cut > 0.0 && high_cut < top {
        Biquad::lowpass(rate, high_cut.max(10.0), 0.707)
    } else {
        Biquad::identity()
    });
    out
}

/// Low and high pass; run twice each, the two parts are in phase.
fn crossover(frequency: f32, rate: f32) -> [Biquad; 2] {
    let f = frequency.clamp(1000.0, rate * 0.45);
    [
        Biquad::lowpass(rate, f, std::f32::consts::FRAC_1_SQRT_2),
        Biquad::highpass(rate, f, std::f32::consts::FRAC_1_SQRT_2),
    ]
}

fn delay_len(ms: f32, rate: f32) -> usize {
    (ms.clamp(1.0, 4000.0) * 0.001 * rate) as usize
}

impl Unit {
    fn new(kind: &AudioFxKind, rate: f32) -> Self {
        match kind {
            AudioFxKind::Eq { low_cut, bands, high_cut } => {
                Self::Eq { filters: eq_filters(*low_cut, bands, *high_cut, rate).into_iter().map(|b| [b, b]).collect() }
            }
            AudioFxKind::Compressor { .. } | AudioFxKind::Limiter { .. } => Self::Dynamics { gain: 0.0, env: 0.0 },
            // A gate starts closed only once it has heard silence.
            AudioFxKind::Gate { .. } => Self::Dynamics { gain: 0.0, env: 1.0 },
            AudioFxKind::DeEsser { frequency, .. } => {
                let [l, h] = crossover(*frequency, rate);
                Self::DeEsser { split: Box::new([[[l; 2]; 2], [[h; 2]; 2]]), gain: 0.0 }
            }
            AudioFxKind::Reverb { size, damping, mix } => {
                Self::Reverb(Box::new(Freeverb::new(rate, *size, *damping, mix.clamp(0.0, 1.0))))
            }
            AudioFxKind::Delay { time, .. } => {
                let n = delay_len(*time, rate);
                Self::Delay { lines: [Delay::new(n), Delay::new(n)] }
            }
            AudioFxKind::Pitch { .. } => Self::Pitch(Shifter::new()),
        }
    }

    /// Takes over new parameters without a gap in the sound. `false`: it has to
    /// be built anew.
    fn update(&mut self, old: &AudioFxKind, new: &AudioFxKind, rate: f32) -> bool {
        match (self, old, new) {
            (Self::Eq { filters }, AudioFxKind::Eq { .. }, AudioFxKind::Eq { low_cut, bands, high_cut }) => {
                for (f, n) in filters.iter_mut().zip(eq_filters(*low_cut, bands, *high_cut, rate)) {
                    f[0].retune(&n);
                    f[1].retune(&n);
                }
                true
            }
            (Self::Dynamics { .. }, a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
            (Self::DeEsser { split, .. }, _, AudioFxKind::DeEsser { frequency, .. }) => {
                for (part, n) in split.iter_mut().zip(crossover(*frequency, rate)) {
                    part.iter_mut().flatten().for_each(|b| b.retune(&n));
                }
                true
            }
            (Self::Reverb(r), _, AudioFxKind::Reverb { size, damping, mix }) => {
                r.set(*size, *damping, mix.clamp(0.0, 1.0));
                true
            }
            (Self::Delay { .. }, AudioFxKind::Delay { time: a, .. }, AudioFxKind::Delay { time: b, .. }) => {
                delay_len(*a, rate) == delay_len(*b, rate)
            }
            (Self::Pitch(_), _, AudioFxKind::Pitch { .. }) => true,
            _ => false,
        }
    }

    fn process(&mut self, kind: &AudioFxKind, buf: &mut [f32], rate: f32) {
        let frames = buf.as_chunks_mut::<2>().0;
        match (self, kind) {
            (Self::Eq { filters }, _) => {
                for f in filters {
                    if f[0].is_identity() {
                        continue;
                    }
                    for x in frames.iter_mut() {
                        x[0] = f[0].process(x[0]);
                        x[1] = f[1].process(x[1]);
                    }
                }
            }
            (Self::Dynamics { gain, .. }, AudioFxKind::Compressor { threshold, ratio, attack, release, makeup }) => {
                let (a, r) = (coef(*attack, rate), coef(*release, rate));
                let slope = 1.0 - 1.0 / ratio.max(1.0);
                for x in frames {
                    let over = level_db(x[0].abs().max(x[1].abs())) - threshold;
                    // 6 dB soft knee.
                    let over = if over <= -3.0 {
                        0.0
                    } else if over < 3.0 {
                        (over + 3.0).powi(2) / 12.0
                    } else {
                        over
                    };
                    let target = -over * slope;
                    let k = if target < *gain { a } else { r };
                    *gain = target + (*gain - target) * k;
                    let g = db_to_gain((*gain + makeup).max(-59.0));
                    x[0] *= g;
                    x[1] *= g;
                }
            }
            (Self::Dynamics { gain, .. }, AudioFxKind::Limiter { ceiling, release }) => {
                let r = coef(*release, rate);
                for x in frames {
                    let target = (ceiling - level_db(x[0].abs().max(x[1].abs()))).min(0.0);
                    *gain = if target < *gain { target } else { target + (*gain - target) * r };
                    let g = 10f32.powf(*gain / 20.0);
                    x[0] *= g;
                    x[1] *= g;
                }
            }
            (Self::Dynamics { gain, env }, AudioFxKind::Gate { threshold, attack, release }) => {
                let (a, r) = (coef(*attack, rate), coef(*release, rate));
                let fall = coef(20.0, rate);
                for x in frames {
                    let level = x[0].abs().max(x[1].abs());
                    *env = level.max(*env * fall);
                    let target = if level_db(*env) >= *threshold { 0.0 } else { -60.0 };
                    let k = if target > *gain { a } else { r };
                    *gain = target + (*gain - target) * k;
                    let g = db_to_gain(*gain);
                    x[0] *= g;
                    x[1] *= g;
                }
            }
            (Self::DeEsser { split, gain }, AudioFxKind::DeEsser { amount, .. }) => {
                let (a, r) = (coef(1.0, rate), coef(60.0, rate));
                for x in frames {
                    let mut part = |p: usize, c: usize, x: f32| {
                        let [a, b] = &mut split[p][c];
                        b.process(a.process(x))
                    };
                    let low = [part(0, 0, x[0]), part(0, 1, x[1])];
                    let s = [part(1, 0, x[0]), part(1, 1, x[1])];
                    let over = (level_db(s[0].abs().max(s[1].abs())) + 36.0).max(0.0);
                    let target = -(over * amount.clamp(0.0, 1.0)).min(24.0);
                    let k = if target < *gain { a } else { r };
                    *gain = target + (*gain - target) * k;
                    let g = db_to_gain(*gain);
                    x[0] = low[0] + s[0] * g;
                    x[1] = low[1] + s[1] * g;
                }
            }
            (Self::Reverb(v), _) => {
                for x in frames {
                    (x[0], x[1]) = v.process(x[0], x[1]);
                }
            }
            (Self::Delay { lines }, AudioFxKind::Delay { feedback, mix, .. }) => {
                let fb = feedback.clamp(0.0, 0.95);
                for x in frames {
                    for (line, x) in lines.iter_mut().zip(x.iter_mut()) {
                        let echo = line.peek_oldest();
                        line.push(*x + echo * fb);
                        *x += echo * mix;
                    }
                }
            }
            (Self::Pitch(s), AudioFxKind::Pitch { semitones }) => {
                let factor = semitone_factor(*semitones);
                if (factor - 1.0).abs() > 1e-4 {
                    for x in frames {
                        s.process(x, factor);
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn semitone_factor(semitones: f32) -> f32 {
    2f32.powf(semitones.clamp(-24.0, 24.0) / 12.0)
}

/// The running effects of one clip or track.
#[derive(Debug, Clone)]
pub struct Chain {
    rate: f32,
    fx: Vec<AudioFx>,
    units: Vec<Unit>,
}

impl Chain {
    pub fn new(fx: &[AudioFx], rate: f32) -> Self {
        Self { rate, fx: fx.to_vec(), units: fx.iter().map(|f| Unit::new(&f.kind, rate)).collect() }
    }

    /// Applies changed settings, keeping what is still sounding.
    pub fn update(&mut self, fx: &[AudioFx]) {
        if self.fx == fx {
            return;
        }
        let old = std::mem::replace(&mut self.fx, fx.to_vec());
        self.units.truncate(fx.len());
        for (i, f) in fx.iter().enumerate() {
            let rate = self.rate;
            if let (Some(u), Some(o)) = (self.units.get_mut(i), old.get(i)) {
                if !u.update(&o.kind, &f.kind, rate) {
                    *u = Unit::new(&f.kind, rate);
                }
            } else {
                self.units.push(Unit::new(&f.kind, rate));
            }
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for (u, f) in self.units.iter_mut().zip(&self.fx) {
            if f.enabled {
                u.process(&f.kind, buf, self.rate);
            }
        }
    }
}

/// Runs a chain over a buffer that is processed ahead of time.
pub fn apply(buf: &mut Vec<f32>, fx: &[AudioFx], rate: f32) {
    for f in fx.iter().filter(|f| f.enabled) {
        if let AudioFxKind::Pitch { semitones } = f.kind {
            *buf = crate::stretch::pitch_shift(buf, semitone_factor(semitones));
        } else {
            Unit::new(&f.kind, rate).process(&f.kind, buf, rate);
        }
    }
}

/// Follows a track and says how far another one is to be turned down.
#[derive(Debug, Clone, Default)]
pub struct Ducker {
    env: f32,
    gain: f32,
}

impl Ducker {
    /// Turns `buf` down while `key` is loud.
    pub fn process(&mut self, d: &cl_model::Duck, key: Option<&[f32]>, buf: &mut [f32], rate: f32) {
        let (a, r) = (coef(d.attack, rate), coef(d.release, rate));
        // Bridges the gaps between syllables.
        let fall = coef(120.0, rate);
        let open = db_to_gain(d.threshold);
        for (i, x) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let k = key.map_or(0.0, |k| k[i * 2].abs().max(k[i * 2 + 1].abs()));
            self.env = k.max(self.env * fall);
            let target = if self.env > open { -d.amount.max(0.0) } else { 0.0 };
            let c = if target < self.gain { a } else { r };
            self.gain = target + (self.gain - target) * c;
            let g = 10f32.powf(self.gain / 20.0);
            x[0] *= g;
            x[1] *= g;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cl_model::EqBand;

    const RATE: f32 = 48_000.0;

    fn tone(f: f32, amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * f * i as f32 / RATE).sin() * amp;
                [v, v]
            })
            .collect()
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    /// Gain in dB of a chain for a steady tone.
    fn gain(kind: AudioFxKind, f: f32, amp: f32) -> f32 {
        let src = tone(f, amp, 48_000);
        let mut out = src.clone();
        Chain::new(&[AudioFx { enabled: true, kind }], RATE).process(&mut out);
        20.0 * (rms(&out[48_000..]) / rms(&src[48_000..])).log10()
    }

    fn eq(low_cut: f32, gain: f32, high_cut: f32) -> AudioFxKind {
        let b = |frequency, gain| EqBand { frequency, gain, q: 1.0 };
        AudioFxKind::Eq { low_cut, bands: [b(100.0, 0.0), b(1000.0, gain), b(4000.0, 0.0), b(10_000.0, 0.0)], high_cut }
    }

    #[test]
    fn eq_shapes_the_spectrum() {
        assert!((gain(eq(0.0, 9.0, 0.0), 1000.0, 0.1) - 9.0).abs() < 0.2);
        assert!(gain(eq(0.0, 9.0, 0.0), 60.0, 0.1).abs() < 0.3);
        assert!(gain(eq(200.0, 0.0, 0.0), 50.0, 0.1) < -20.0);
        assert!(gain(eq(0.0, 0.0, 2000.0), 12_000.0, 0.1) < -25.0);
    }

    #[test]
    fn dynamics_act_above_or_below_their_threshold() {
        let comp =
            |threshold| AudioFxKind::Compressor { threshold, ratio: 4.0, attack: 5.0, release: 200.0, makeup: 0.0 };
        assert!(gain(comp(-10.0), 440.0, 0.05).abs() < 0.1);
        let g = gain(comp(-26.0), 440.0, 0.5);
        assert!((-16.5..-12.0).contains(&g), "{g}");
        let g = gain(AudioFxKind::Limiter { ceiling: -12.0, release: 50.0 }, 440.0, 1.0);
        assert!((-13.0..-11.0).contains(&g), "{g}");
        let gate = |threshold| AudioFxKind::Gate { threshold, attack: 2.0, release: 80.0 };
        assert!(gain(gate(-40.0), 440.0, 0.3).abs() < 0.1);
        assert!(gain(gate(-20.0), 440.0, 0.01) < -40.0);
        let ess = AudioFxKind::DeEsser { frequency: 5000.0, amount: 0.8 };
        assert!(gain(ess.clone(), 8000.0, 0.3) < -6.0);
        assert!(gain(ess, 300.0, 0.3).abs() < 0.5);
    }

    #[test]
    fn delay_and_reverb_ring_on() {
        let mut buf = vec![0.0; 48_000 * 2];
        buf[0] = 1.0;
        let mut d = buf.clone();
        let kind = AudioFxKind::Delay { time: 100.0, feedback: 0.5, mix: 0.5 };
        Chain::new(&[AudioFx { enabled: true, kind }], RATE).process(&mut d);
        assert!((d[4800 * 2] - 0.5).abs() < 1e-3 && (d[9600 * 2] - 0.25).abs() < 1e-3);
        let kind = AudioFxKind::Reverb { size: 0.8, damping: 0.3, mix: 0.6 };
        Chain::new(&[AudioFx { enabled: true, kind }], RATE).process(&mut buf);
        assert!(buf[20_000..].iter().any(|v| v.abs() > 1e-4));
    }

    #[test]
    fn pitch_moves_the_tone() {
        let freq = |b: &[f32]| {
            let m: Vec<f32> = b[9600..].chunks(2).map(|c| c[0]).collect();
            m.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * RATE / m.len() as f32
        };
        let fx = [AudioFx { enabled: true, kind: AudioFxKind::Pitch { semitones: 12.0 } }];
        let mut live = tone(440.0, 0.5, 48_000);
        let mut ahead = live.clone();
        Chain::new(&fx, RATE).process(&mut live);
        apply(&mut ahead, &fx, RATE);
        assert!((freq(&live) - 880.0).abs() < 45.0, "{}", freq(&live));
        assert!((freq(&ahead) - 880.0).abs() < 30.0, "{}", freq(&ahead));
    }

    #[test]
    fn block_size_does_not_matter_and_updates_do_not_click() {
        let fx = |g| {
            vec![
                AudioFx { enabled: true, kind: eq(80.0, g, 9000.0) },
                AudioFx { enabled: true, kind: AudioFxKind::Reverb { size: 0.5, damping: 0.5, mix: 0.4 } },
            ]
        };
        let src = tone(300.0, 0.3, 9600);
        let mut whole = src.clone();
        Chain::new(&fx(3.0), RATE).process(&mut whole);
        let mut parts = src.clone();
        let mut c = Chain::new(&fx(3.0), RATE);
        for b in parts.chunks_mut(2 * 117) {
            c.process(b);
        }
        assert_eq!(whole, parts);
        let mut out = src;
        let mut c = Chain::new(&fx(3.0), RATE);
        for (i, b) in out.chunks_mut(960).enumerate() {
            c.update(&fx(3.0 + i as f32 * 0.2));
            c.process(b);
        }
        let jump =
            out.chunks(2).map(|c| c[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.05, "{jump}");
    }

    #[test]
    fn ducking_follows_the_other_track() {
        let d = cl_model::Duck {
            source: cl_core::TrackId::new(),
            amount: 12.0,
            threshold: -30.0,
            attack: 20.0,
            release: 100.0,
        };
        let mut buf = tone(200.0, 0.5, 48_000);
        let mut key = tone(500.0, 0.3, 24_000);
        key.resize(buf.len(), 0.0);
        let before = rms(&buf[..9600]);
        Ducker::default().process(&d, Some(&key), &mut buf, RATE);
        let during = 20.0 * (rms(&buf[24_000..43_200]) / before).log10();
        let after = 20.0 * (rms(&buf[91_200..]) / before).log10();
        assert!((during + 12.0).abs() < 0.5, "{during}");
        assert!(after > -2.0, "{after}");
    }
}
