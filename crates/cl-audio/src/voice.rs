//! Classic DSP voice changer presets (§11).

use crate::dsp::{Biquad, Delay, Freeverb};
use crate::stretch::pitch_shift;
use crate::{CHANNELS, RATE};
use cl_model::{VoiceFx, VoicePreset};

fn soft_clip(x: f32) -> f32 {
    x.tanh()
}

/// Applies a voice preset to an interleaved stereo buffer in place.
pub fn apply(buf: &mut Vec<f32>, fx: &VoiceFx) {
    let rate = RATE as f32;
    let amount = fx.amount.clamp(0.0, 1.0);
    let tone = fx.tone.clamp(0.0, 1.0);
    let frames = buf.len() / CHANNELS;
    match fx.preset {
        VoicePreset::Chipmunk => *buf = pitch_shift(buf, 1.4 + 0.4 * amount),
        VoicePreset::Deep => *buf = pitch_shift(buf, 0.8 - 0.25 * amount),
        VoicePreset::Alien => {
            *buf = pitch_shift(buf, 1.25 + 0.2 * amount);
            let mut d = [Delay::new(1024), Delay::new(1024)];
            for i in 0..frames {
                let lfo = (2.0 * std::f32::consts::PI * 0.3 * i as f32 / rate).sin();
                let delay = 120.0 + 100.0 * lfo * (0.5 + tone);
                for ch in 0..CHANNELS {
                    let x = buf[i * CHANNELS + ch];
                    d[ch].push(x);
                    buf[i * CHANNELS + ch] = 0.6 * x + 0.6 * d[ch].read_frac(delay);
                }
            }
        }
        VoicePreset::Robot => {
            let f = 60.0 + 120.0 * tone;
            let mut comb = [Delay::new((rate / f) as usize), Delay::new((rate / f) as usize)];
            for i in 0..frames {
                let m = (2.0 * std::f32::consts::PI * f * i as f32 / rate).sin();
                for ch in 0..CHANNELS {
                    let x = buf[i * CHANNELS + ch] * (0.4 + 0.6 * m.abs());
                    let y = x + 0.5 * comb[ch].tick(x) * (0.5 + amount * 0.5);
                    buf[i * CHANNELS + ch] = y;
                }
            }
        }
        VoicePreset::Echo => {
            let d = (rate * (0.15 + 0.35 * tone)) as usize;
            let fb = 0.25 + 0.45 * amount;
            let mut lines = [Delay::new(d), Delay::new(d)];
            for i in 0..frames {
                for ch in 0..CHANNELS {
                    let x = buf[i * CHANNELS + ch];
                    let y = lines[ch].peek_oldest();
                    let out = x + y * fb;
                    lines[ch].tick(out);
                    buf[i * CHANNELS + ch] = out;
                }
            }
        }
        VoicePreset::Reverb => {
            let mut v = Freeverb::new(rate, 0.5 + 0.45 * amount, 0.3 + 0.5 * tone, 0.25 + 0.5 * amount);
            for i in 0..frames {
                let (l, r) = v.process(buf[i * 2], buf[i * 2 + 1]);
                buf[i * 2] = l;
                buf[i * 2 + 1] = r;
            }
        }
        VoicePreset::Megaphone | VoicePreset::Telephone => {
            let (lo, hi, drive) = if fx.preset == VoicePreset::Megaphone {
                (500.0, 3500.0, 2.5 + 3.0 * amount)
            } else {
                (300.0, 3400.0, 1.2 + amount)
            };
            let mut f = [
                [Biquad::highpass(rate, lo, 0.7), Biquad::lowpass(rate, hi, 0.7)],
                [Biquad::highpass(rate, lo, 0.7), Biquad::lowpass(rate, hi, 0.7)],
            ];
            for i in 0..frames {
                for ch in 0..CHANNELS {
                    let x = buf[i * CHANNELS + ch];
                    let hp = f[ch][0].process(x);
                    let y = f[ch][1].process(hp);
                    let mut z = soft_clip(y * drive) / drive.sqrt();
                    if fx.preset == VoicePreset::Telephone {
                        let q = 2f32.powf(6.0 + 6.0 * (1.0 - tone));
                        z = (z * q).round() / q;
                    }
                    buf[i * CHANNELS + ch] = z;
                }
            }
        }
        VoicePreset::Tremble => {
            let mut d = [Delay::new(2048), Delay::new(2048)];
            let hz = 4.0 + 6.0 * tone;
            let depth = 30.0 + 150.0 * amount;
            for i in 0..frames {
                let lfo = (2.0 * std::f32::consts::PI * hz * i as f32 / rate).sin();
                for ch in 0..CHANNELS {
                    d[ch].push(buf[i * CHANNELS + ch]);
                    buf[i * CHANNELS + ch] = d[ch].read_frac(200.0 + depth * lfo);
                }
            }
        }
        VoicePreset::Synth => {
            let up = pitch_shift(buf, 2.0);
            for (i, v) in buf.iter_mut().enumerate() {
                let m = 0.6 * *v + 0.4 * amount.max(0.3) * up.get(i).copied().unwrap_or(0.0);
                *v = soft_clip(m * (1.0 + 2.0 * tone));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_finite_and_same_length() {
        let src: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let v = (i as f32 * 0.05).sin() * 0.5;
                [v, v]
            })
            .collect();
        for p in VoicePreset::ALL {
            let mut b = src.clone();
            apply(&mut b, &VoiceFx { preset: p, amount: 0.5, tone: 0.5 });
            assert_eq!(b.len(), src.len(), "{p:?}");
            assert!(b.iter().all(|v| v.is_finite()), "{p:?}");
            assert_ne!(b, src, "{p:?} changed nothing");
        }
    }
}
