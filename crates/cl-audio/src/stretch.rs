//! Resampling and WSOLA time-stretching on interleaved stereo buffers.
//!
//! * [`resample_to`] changes length *and* pitch (CapCut "Change pitch").
//! * [`wsola`] changes length while preserving pitch (default speed mode).
//! * [`pitch_shift`] = WSOLA + resample (voice changer), length preserved.

use crate::CHANNELS;

fn frame(buf: &[f32], i: isize, ch: usize) -> f32 {
    let n = (buf.len() / CHANNELS) as isize;
    if n == 0 {
        return 0.0;
    }
    let i = i.clamp(0, n - 1) as usize;
    buf[i * CHANNELS + ch]
}

/// Cubic (Catmull-Rom) resampling of `src` to exactly `out_frames` frames.
pub fn resample_to(src: &[f32], out_frames: usize) -> Vec<f32> {
    let n = src.len() / CHANNELS;
    let mut out = vec![0.0; out_frames * CHANNELS];
    if n == 0 || out_frames == 0 {
        return out;
    }
    let step = n as f64 / out_frames as f64;
    for j in 0..out_frames {
        let pos = j as f64 * step;
        let i = pos.floor() as isize;
        let t = (pos - pos.floor()) as f32;
        for ch in 0..CHANNELS {
            let p0 = frame(src, i - 1, ch);
            let p1 = frame(src, i, ch);
            let p2 = frame(src, i + 1, ch);
            let p3 = frame(src, i + 2, ch);
            let v =
                p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
            out[j * CHANNELS + ch] = v;
        }
    }
    out
}

/// Variable-rate resampling: `pos(j)` gives the source frame for output frame `j`.
pub fn resample_map(src: &[f32], out_frames: usize, pos: impl Fn(usize) -> f64) -> Vec<f32> {
    let mut out = vec![0.0; out_frames * CHANNELS];
    for j in 0..out_frames {
        let p = pos(j);
        let i = p.floor() as isize;
        let t = (p - p.floor()) as f32;
        for ch in 0..CHANNELS {
            let a = frame(src, i, ch);
            let b = frame(src, i + 1, ch);
            out[j * CHANNELS + ch] = a + (b - a) * t;
        }
    }
    out
}

const WIN: usize = 1536;
const HOP_OUT: usize = WIN / 2;
const SEARCH: isize = 384;

/// WSOLA time-stretch of `src` to exactly `out_frames` frames (pitch kept).
pub fn wsola(src: &[f32], out_frames: usize) -> Vec<f32> {
    let n = src.len() / CHANNELS;
    if n < WIN * 2 || out_frames < WIN * 2 {
        return resample_to(src, out_frames);
    }
    let ratio = n as f64 / out_frames as f64; // source frames per output frame
    let window: Vec<f32> =
        (0..WIN).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WIN as f32).cos()).collect();
    let mut out = vec![0.0f32; (out_frames + WIN) * CHANNELS];
    let mut norm = vec![0.0f32; out_frames + WIN];
    let mono = |i: isize| -> f32 { f32::midpoint(frame(src, i, 0), frame(src, i, 1)) };
    let mut prev_tail: isize = 0; // source index continuing the previous grain
    let mut k = 0usize;
    loop {
        let out_pos = k * HOP_OUT;
        if out_pos >= out_frames {
            break;
        }
        let nominal = (out_pos as f64 * ratio) as isize;
        // Find the offset whose start best matches the natural continuation.
        let mut best = nominal;
        if k > 0 {
            let mut best_score = f32::MIN;
            let cmp = WIN as isize / 4;
            for d in (-SEARCH..=SEARCH).step_by(8) {
                let cand = nominal + d;
                if cand < 0 || cand + WIN as isize >= n as isize {
                    continue;
                }
                let mut s = 0.0f32;
                for i in (0..cmp).step_by(4) {
                    s += mono(cand + i) * mono(prev_tail + i);
                }
                if s > best_score {
                    best_score = s;
                    best = cand;
                }
            }
        }
        for i in 0..WIN {
            let w = window[i];
            for ch in 0..CHANNELS {
                out[(out_pos + i) * CHANNELS + ch] += frame(src, best + i as isize, ch) * w;
            }
            norm[out_pos + i] += w;
        }
        prev_tail = best + HOP_OUT as isize;
        k += 1;
    }
    out.truncate(out_frames * CHANNELS);
    for (i, w) in norm.iter().take(out_frames).enumerate() {
        let g = if *w > 1e-3 { 1.0 / w } else { 1.0 };
        for ch in 0..CHANNELS {
            out[i * CHANNELS + ch] *= g;
        }
    }
    out
}

/// Pitch shift by `factor` (2.0 = one octave up), duration preserved.
pub fn pitch_shift(src: &[f32], factor: f32) -> Vec<f32> {
    let n = src.len() / CHANNELS;
    if (factor - 1.0).abs() < 1e-3 || n == 0 {
        return src.to_vec();
    }
    let stretched = wsola(src, ((n as f32) * factor) as usize);
    resample_to(&stretched, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * f * i as f32 / 48_000.0).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    /// Dominant frequency by zero crossings.
    fn freq(buf: &[f32]) -> f32 {
        let m: Vec<f32> = buf.chunks(2).map(|c| c[0]).collect();
        let z = m.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        z as f32 * 48_000.0 / m.len() as f32
    }

    #[test]
    fn durations_exact() {
        let s = sine(440.0, 48_000);
        for out in [24_000, 48_000, 96_000, 12_345] {
            assert_eq!(wsola(&s, out).len(), out * 2);
            assert_eq!(resample_to(&s, out).len(), out * 2);
        }
    }

    #[test]
    fn wsola_keeps_pitch_resample_changes_it() {
        let s = sine(440.0, 96_000);
        let slow = wsola(&s, 144_000);
        assert!((freq(&slow[4800..]) - 440.0).abs() < 15.0, "wsola {}", freq(&slow));
        let chip = resample_to(&s, 48_000);
        assert!((freq(&chip) - 880.0).abs() < 20.0, "resample {}", freq(&chip));
        let up = pitch_shift(&s, 1.5);
        assert_eq!(up.len(), s.len());
        assert!((freq(&up[4800..]) - 660.0).abs() < 25.0, "pitch {}", freq(&up));
    }

    #[test]
    fn resample_snr_on_identity() {
        let s = sine(1000.0, 4800);
        let r = resample_to(&s, 4800);
        let err: f32 = s.iter().zip(&r).map(|(a, b)| (a - b).powi(2)).sum();
        assert!(err < 1e-6);
    }
}
