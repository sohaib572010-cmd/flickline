//! Built-in sound effects (§20): authentic studio-mastered CC0 1.0 WAV clips in
//! `assets/sfx/*.wav` (48 kHz 16-bit PCM), embedded into the binary so desktop
//! bundles work offline out of the box, with procedural synthesis fallback.

use std::f32::consts::TAU;

pub const RATE: u32 = 48_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sfx {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub duration: f32,
}

pub const ALL: [Sfx; 36] = [
    Sfx { id: "whoosh", name: "Whoosh", category: "Transitions", duration: 0.55 },
    Sfx { id: "swoosh", name: "Swoosh", category: "Transitions", duration: 0.20 },
    Sfx { id: "reverse_whoosh", name: "Reverse Whoosh", category: "Transitions", duration: 0.84 },
    Sfx { id: "rise", name: "Cinematic Riser", category: "Transitions", duration: 2.19 },
    Sfx { id: "zoom_in", name: "Zoom In", category: "Transitions", duration: 0.57 },
    Sfx { id: "swipe", name: "Screen Swipe", category: "Transitions", duration: 0.28 },
    Sfx { id: "impact", name: "Deep Impact", category: "Impacts", duration: 1.20 },
    Sfx { id: "thud", name: "Heavy Thud", category: "Impacts", duration: 0.32 },
    Sfx { id: "cinematic_boom", name: "Cinematic Boom", category: "Impacts", duration: 1.69 },
    Sfx { id: "trailer_hit", name: "Trailer Drum Hit", category: "Impacts", duration: 2.18 },
    Sfx { id: "sub_drop", name: "Bass Sub Drop", category: "Impacts", duration: 1.18 },
    Sfx { id: "pop", name: "Pop", category: "UI & Clicks", duration: 0.06 },
    Sfx { id: "bubble", name: "Bubble Pop", category: "UI & Clicks", duration: 0.13 },
    Sfx { id: "click", name: "Mouse Click", category: "UI & Clicks", duration: 0.09 },
    Sfx { id: "button", name: "Button Press", category: "UI & Clicks", duration: 0.02 },
    Sfx { id: "tick", name: "Clock Tick", category: "UI & Clicks", duration: 3.04 },
    Sfx { id: "glitch", name: "Digital Glitch", category: "UI & Clicks", duration: 0.24 },
    Sfx { id: "ding", name: "Bell Ding", category: "Alerts", duration: 1.06 },
    Sfx { id: "chime", name: "Bright Chime", category: "Alerts", duration: 0.96 },
    Sfx { id: "notification", name: "Message Ping", category: "Alerts", duration: 0.61 },
    Sfx { id: "success", name: "Success Fanfare", category: "Alerts", duration: 0.61 },
    Sfx { id: "error", name: "Error Tone", category: "Alerts", duration: 0.90 },
    Sfx { id: "sparkle", name: "Magic Sparkle", category: "Alerts", duration: 1.10 },
    Sfx { id: "countdown", name: "3-2-1 Countdown", category: "Alerts", duration: 3.60 },
    Sfx { id: "typing", name: "Keyboard Typing", category: "Foley", duration: 1.66 },
    Sfx { id: "shutter", name: "Camera Shutter", category: "Foley", duration: 0.18 },
    Sfx { id: "page_turn", name: "Page Flip", category: "Foley", duration: 0.54 },
    Sfx { id: "doorbell", name: "Doorbell", category: "Foley", duration: 1.71 },
    Sfx { id: "coin", name: "Coin Drop", category: "Foley", duration: 0.68 },
    Sfx { id: "cash_register", name: "Cash Register", category: "Foley", duration: 0.91 },
    Sfx { id: "applause", name: "Crowd Applause", category: "Celebration", duration: 4.58 },
    Sfx { id: "party_popper", name: "Party Popper", category: "Celebration", duration: 0.95 },
    Sfx { id: "clap", name: "Hand Clap", category: "Celebration", duration: 0.17 },
    Sfx { id: "poof", name: "Magic Poof", category: "Celebration", duration: 0.62 },
    Sfx { id: "boing", name: "Spring Boing", category: "Playful", duration: 0.90 },
    Sfx { id: "bounce", name: "Ball Bounce", category: "Playful", duration: 0.93 },
];

/// Returns embedded WAV bytes for a bundled sound effect (`"whoosh.wav"` or `"sfx/whoosh.wav"`).
pub fn embedded_wav(file: &str) -> Option<&'static [u8]> {
    let name = file.strip_prefix("sfx/").unwrap_or(file);
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return None;
    }
    crate::embedded::SFX.iter().find(|(n, _)| *n == name).map(|(_, bytes)| *bytes)
}

/// Reads WAV bytes for a bundled sound effect, preferring the embedded studio clip
/// and falling back to procedural synthesis if an id is known without a file.
pub fn read_wav(file: &str) -> Option<Vec<u8>> {
    if let Some(bytes) = embedded_wav(file) {
        return Some(bytes.to_vec());
    }
    let name = file.strip_prefix("sfx/").unwrap_or(file);
    let stem = name.strip_suffix(".wav")?;
    let samples = synthesize(stem);
    if samples.is_empty() { None } else { Some(wav_bytes(&samples)) }
}

/// Deterministic xorshift noise.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn secs(s: f32) -> usize {
    (s * RATE as f32) as usize
}

fn env(i: usize, n: usize, attack: f32, decay_pow: f32) -> f32 {
    let t = i as f32 / n as f32;
    let a = (t / attack.max(1e-4)).min(1.0);
    a * (1.0 - t).powf(decay_pow)
}

fn tone(out: &mut [f32], start: usize, len: usize, f0: f32, f1: f32, amp: f32, decay: f32) {
    let mut ph = 0.0f32;
    for i in 0..len {
        let Some(o) = out.get_mut(start + i) else { break };
        let t = i as f32 / len as f32;
        let f = f0 + (f1 - f0) * t;
        ph += TAU * f / RATE as f32;
        *o += ph.sin() * amp * env(i, len, 0.01, decay);
    }
}

fn filtered_noise(out: &mut [f32], len: usize, seed: u32, cutoff: impl Fn(f32) -> f32, amp: impl Fn(f32) -> f32) {
    let mut n = Noise(seed);
    let (mut lp, mut lp2) = (0.0f32, 0.0f32);
    for (i, o) in out.iter_mut().take(len).enumerate() {
        let t = i as f32 / len as f32;
        let a = (TAU * cutoff(t) / RATE as f32).min(1.0);
        lp += a * (n.next() - lp);
        lp2 += a * (lp - lp2);
        *o += lp2 * amp(t);
    }
}

/// Synthesizes an effect as mono f32 samples.
pub fn synthesize(id: &str) -> Vec<f32> {
    let mut v: Vec<f32>;
    match id {
        "whoosh" | "swoosh" => {
            let dur = if id == "whoosh" { 0.9 } else { 0.45 };
            v = vec![0.0; secs(dur)];
            let n = v.len();
            filtered_noise(
                &mut v,
                n,
                7,
                |t| 300.0 + 5000.0 * (t * std::f32::consts::PI).sin(),
                |t| (t * std::f32::consts::PI).sin().powf(1.5) * 2.5,
            );
        }
        "pop" => {
            v = vec![0.0; secs(0.15)];
            let n = v.len();
            tone(&mut v, 0, n, 900.0, 200.0, 0.8, 3.0);
        }
        "click" | "tick" => {
            v = vec![0.0; secs(0.05)];
            let n = v.len();
            filtered_noise(&mut v, n, 3, |_| 6000.0, |t| (1.0 - t).powi(8) * 3.0);
            tone(&mut v, 0, n, if id == "tick" { 2400.0 } else { 1500.0 }, 1400.0, 0.4, 10.0);
        }
        "ding" | "chime" => {
            v = vec![0.0; secs(1.6)];
            let n = v.len();
            let base = if id == "ding" { 1320.0 } else { 880.0 };
            for (k, m) in [1.0, 2.76, 5.4, 8.93].iter().enumerate() {
                tone(&mut v, 0, n, base * m, base * m, 0.4 / (k as f32 + 1.0), 2.5 + k as f32);
            }
            if id == "chime" {
                tone(&mut v, secs(0.18), n - secs(0.18), 1320.0, 1320.0, 0.25, 3.0);
            }
        }
        "rise" => {
            v = vec![0.0; secs(1.5)];
            let n = v.len();
            let mut ph = 0.0f32;
            for (i, o) in v.iter_mut().enumerate() {
                let t = i as f32 / n as f32;
                ph += TAU * (200.0 + 1800.0 * t * t) / RATE as f32;
                *o = (ph.sin() * 0.3 + (ph * 2.01).sin() * 0.15) * t;
            }
            filtered_noise(&mut v, n, 11, |t| 500.0 + 6000.0 * t, |t| t * t * 0.8);
        }
        "impact" | "thud" => {
            let dur = if id == "impact" { 1.2 } else { 0.4 };
            v = vec![0.0; secs(dur)];
            let n = v.len();
            tone(&mut v, 0, n, 110.0, 35.0, 1.0, 4.0);
            let nn = secs(0.15).min(n);
            filtered_noise(&mut v, nn, 5, |_| 2500.0, |t| (1.0 - t).powi(3) * if id == "impact" { 2.0 } else { 0.8 });
        }
        "typing" => {
            v = vec![0.0; secs(1.2)];
            let mut n = Noise(42);
            let mut pos = 0usize;
            while pos + secs(0.03) < v.len() {
                let mut click = vec![0.0; secs(0.03)];
                let cl = click.len();
                filtered_noise(&mut click, cl, 9 + pos as u32, |_| 4000.0, |t| (1.0 - t).powi(10) * 2.5);
                for (i, c) in click.iter().enumerate() {
                    v[pos + i] += c;
                }
                pos += secs(0.07 + 0.08 * (n.next() * 0.5 + 0.5));
            }
        }
        "shutter" => {
            v = vec![0.0; secs(0.35)];
            for start in [0usize, secs(0.12)] {
                let mut c = vec![0.0; secs(0.06)];
                let cl = c.len();
                filtered_noise(&mut c, cl, 21 + start as u32, |_| 5000.0, |t| (1.0 - t).powi(5) * 3.0);
                for (i, s) in c.iter().enumerate() {
                    v[start + i] += s;
                }
            }
        }
        "notification" | "success" => {
            v = vec![0.0; secs(0.9)];
            let notes: &[f32] = if id == "success" { &[523.25, 659.25, 783.99, 1046.5] } else { &[880.0, 1174.66] };
            let step = secs(0.12);
            for (k, f) in notes.iter().enumerate() {
                let len = v.len() - k * step;
                tone(&mut v, k * step, len, *f, *f, 0.35, 3.0);
            }
        }
        "laser" => {
            v = vec![0.0; secs(0.4)];
            let n = v.len();
            tone(&mut v, 0, n, 2500.0, 300.0, 0.6, 1.5);
        }
        "coin" => {
            v = vec![0.0; secs(0.5)];
            let n = v.len();
            tone(&mut v, 0, secs(0.08), 987.77, 987.77, 0.4, 0.2);
            tone(&mut v, secs(0.08), n - secs(0.08), 1318.5, 1318.5, 0.4, 2.0);
        }
        "bubble" => {
            v = vec![0.0; secs(0.25)];
            let n = v.len();
            tone(&mut v, 0, n, 300.0, 1200.0, 0.6, 2.5);
        }
        "glitch" => {
            v = vec![0.0; secs(0.6)];
            let mut n = Noise(77);
            let mut i = 0;
            while i < v.len() {
                let seg = secs(0.02 + 0.04 * (n.next() * 0.5 + 0.5)).max(1);
                let f = 100.0 + 2000.0 * (n.next() * 0.5 + 0.5);
                let a = f32::midpoint(n.next() * 0.5, 0.5);
                for k in 0..seg.min(v.len() - i) {
                    v[i + k] = ((TAU * f * k as f32 / RATE as f32).sin().signum()) * a;
                }
                i += seg;
            }
        }
        "boing" => {
            v = vec![0.0; secs(0.8)];
            let n = v.len();
            let mut ph = 0.0f32;
            for (i, o) in v.iter_mut().enumerate() {
                let t = i as f32 / n as f32;
                let f = 200.0 + 150.0 * (TAU * 9.0 * t).sin() * (1.0 - t);
                ph += TAU * f / RATE as f32;
                *o = ph.sin() * 0.6 * (1.0 - t).powi(2);
            }
        }
        "error" => {
            v = vec![0.0; secs(0.5)];
            for k in 0..2 {
                let s = k * secs(0.22);
                for i in 0..secs(0.18) {
                    if let Some(o) = v.get_mut(s + i) {
                        *o += ((TAU * 180.0 * i as f32 / RATE as f32).sin()).signum() * 0.25;
                    }
                }
            }
        }
        "drumroll" => {
            v = vec![0.0; secs(2.0)];
            let mut pos = 0usize;
            let mut k = 0u32;
            while pos + secs(0.05) < v.len() {
                let mut hit = vec![0.0; secs(0.05)];
                let hl = hit.len();
                filtered_noise(&mut hit, hl, 100 + k, |_| 1800.0, |t| (1.0 - t).powi(4) * 2.0);
                let g = 0.4 + 0.6 * pos as f32 / v.len() as f32;
                for (i, h) in hit.iter().enumerate() {
                    v[pos + i] += h * g;
                }
                pos += secs(0.045);
                k += 1;
            }
        }
        _ => v = Vec::new(),
    }
    // Normalize to -1 dBFS peak.
    let peak = v.iter().fold(0.0f32, |a, s| a.max(s.abs()));
    if peak > 0.0 {
        let g = 0.89 / peak;
        for s in &mut v {
            *s *= g;
        }
    }
    v
}

/// Encodes mono samples as a 16-bit PCM WAV file.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sfx_embedded_valid_wav() {
        for s in ALL {
            let file = format!("{}.wav", s.id);
            let bytes = read_wav(&file).unwrap_or_default();
            assert!(bytes.len() > 44, "{} wav too short: {}", s.id, bytes.len());
            assert_eq!(&bytes[0..4], b"RIFF", "{} missing RIFF header", s.id);
            assert_eq!(&bytes[8..12], b"WAVE", "{} missing WAVE header", s.id);
            assert!(s.duration > 0.0, "{} missing duration", s.id);
            assert!(!s.category.is_empty(), "{} missing category", s.id);
        }
        let w = wav_bytes(&[0.0, 0.5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 48);
    }
}
