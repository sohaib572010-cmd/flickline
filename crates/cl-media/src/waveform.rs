//! Waveform peaks (§10.6): min/max `i8` pairs per 256 samples (level 0),
//! then ×4 reductions per level.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;

pub const BASE_BLOCK: usize = 256;
pub const RATE: u32 = 48_000;

/// Peak pyramid; `levels[0]` has one (min, max) pair per 256 samples.
#[derive(Debug, Clone, Default)]
pub struct Peaks {
    pub levels: Vec<Vec<i8>>,
}

fn q(v: f32) -> i8 {
    (v.clamp(-1.0, 1.0) * 127.0).round() as i8
}

/// Builds level 0 from mono samples, then the ×4 pyramid.
pub fn from_samples(samples: &[f32]) -> Peaks {
    let mut l0 = Vec::with_capacity(samples.len() / BASE_BLOCK * 2 + 2);
    for block in samples.chunks(BASE_BLOCK) {
        let (mut mn, mut mx) = (f32::MAX, f32::MIN);
        for &s in block {
            mn = mn.min(s);
            mx = mx.max(s);
        }
        l0.push(q(mn));
        l0.push(q(mx));
    }
    pyramid(l0)
}

fn pyramid(l0: Vec<i8>) -> Peaks {
    let mut levels = vec![l0];
    while levels.last().is_some_and(|l| l.len() > 2 * 64) {
        let prev = levels.last().map_or_default(Vec::as_slice);
        let mut next = Vec::with_capacity(prev.len() / 4 + 2);
        for chunk in prev.chunks(8) {
            let mn = chunk.iter().step_by(2).copied().min().unwrap_or(0);
            let mx = chunk.iter().skip(1).step_by(2).copied().max().unwrap_or(0);
            next.push(mn);
            next.push(mx);
        }
        levels.push(next);
        if levels.len() >= 8 {
            break;
        }
    }
    Peaks { levels }
}

/// Streams the file's audio (mono, 48 kHz) through ffmpeg and builds peaks.
pub fn generate(path: &Path) -> Result<Peaks> {
    let mut c = ffmpeg();
    c.arg("-i").arg(path).args(["-vn", "-sn", "-ac", "1", "-ar"]).arg(RATE.to_string()).args(["-f", "f32le", "pipe:1"]);
    c.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| MediaError::Tool(e.to_string()))?;
    let mut so = child.stdout.take().ok_or_else(|| MediaError::Decode("no stdout".into()))?;
    let mut buf = vec![0u8; BASE_BLOCK * 4 * 256];
    let mut carry: Vec<f32> = Vec::new();
    let mut l0 = Vec::new();
    loop {
        let n = so.read(&mut buf)?;
        if n == 0 {
            break;
        }
        carry.extend(buf[..n - n % 4].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        let whole = carry.len() / BASE_BLOCK * BASE_BLOCK;
        for block in carry[..whole].chunks(BASE_BLOCK) {
            let (mut mn, mut mx) = (f32::MAX, f32::MIN);
            for &s in block {
                mn = mn.min(s);
                mx = mx.max(s);
            }
            l0.push(q(mn));
            l0.push(q(mx));
        }
        carry.drain(..whole);
    }
    if !carry.is_empty() {
        let mn = carry.iter().copied().fold(f32::MAX, f32::min);
        let mx = carry.iter().copied().fold(f32::MIN, f32::max);
        l0.push(q(mn));
        l0.push(q(mx));
    }
    let _ = child.wait();
    Ok(pyramid(l0))
}

/// Writes `level{n}.bin` files (raw i8 pairs) into `dir`.
pub fn write(dir: &Path, p: &Peaks) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for (i, l) in p.levels.iter().enumerate() {
        let bytes: Vec<u8> = l.iter().map(|v| v.to_ne_bytes()[0]).collect();
        std::fs::write(dir.join(format!("level{i}.bin")), bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_pyramid() {
        let samples: Vec<f32> = (0..256 * 1024).map(|i| ((i as f32) * 0.01).sin()).collect();
        let p = from_samples(&samples);
        assert_eq!(p.levels[0].len(), 2048);
        assert_eq!(p.levels[1].len(), 512);
        assert!(p.levels[0][1] > 120 && p.levels[0].iter().step_by(2).any(|v| *v < -120));
    }
}
