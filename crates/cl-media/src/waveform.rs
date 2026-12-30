//! Waveforms for the timeline (§10.6): for every 256 samples at 48 kHz six
//! bytes, lowest, highest and mean level (RMS) of the left side, then of the
//! right side, each as `i8`.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;

pub const BLOCK: usize = 256;
pub const RATE: u32 = 48_000;
/// Bytes per block.
pub const STRIDE: usize = 6;

fn q(v: f32) -> u8 {
    ((v.clamp(-1.0, 1.0) * 127.0).round() as i8).to_ne_bytes()[0]
}

fn put(block: &[[f32; 2]], out: &mut Vec<u8>) {
    for side in 0..2 {
        let (mut lo, mut hi, mut sum) = (0.0f32, 0.0f32, 0.0f32);
        for f in block {
            let v = f[side];
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v * v;
        }
        out.extend_from_slice(&[q(lo), q(hi), q((sum / block.len().max(1) as f32).sqrt())]);
    }
}

/// The waveform of stereo frames at 48 kHz.
pub fn from_frames(frames: &[[f32; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames.len().div_ceil(BLOCK) * STRIDE);
    frames.chunks(BLOCK).for_each(|b| put(b, &mut out));
    out
}

/// Decodes the file's sound with ffmpeg and measures it as it comes in.
pub fn generate(path: &Path) -> Result<Vec<u8>> {
    let mut c = ffmpeg();
    c.arg("-i").arg(path).args(["-vn", "-sn", "-ac", "2", "-ar"]).arg(RATE.to_string()).args(["-f", "f32le", "pipe:1"]);
    c.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| MediaError::Tool(e.to_string()))?;
    let mut so = child.stdout.take().ok_or_else(|| MediaError::Decode("no stdout".into()))?;
    let mut buf = vec![0u8; BLOCK * 8 * 64];
    let mut out = Vec::new();
    loop {
        // Whole blocks, except at the end.
        let mut n = 0;
        while n < buf.len() {
            match so.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        let frames: Vec<[f32; 2]> = buf[..n]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| [f32::from_le_bytes([b[0], b[1], b[2], b[3]]), f32::from_le_bytes([b[4], b[5], b[6], b[7]])])
            .collect();
        out.extend(from_frames(&frames));
        if n < buf.len() {
            break;
        }
    }
    let _ = child.wait();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_have_peaks_and_loudness() {
        let wave: Vec<[f32; 2]> = (0..BLOCK * 10 + 7)
            .map(|i| {
                let v = (i as f32 * std::f32::consts::TAU / 64.0).sin();
                [v, v * 0.25]
            })
            .collect();
        let w = from_frames(&wave);
        assert_eq!(w.len(), 11 * STRIDE);
        let b: Vec<i8> = w[..STRIDE].iter().map(|v| i8::from_ne_bytes([*v])).collect();
        assert_eq!(b, [-127, 127, 90, -32, 32, 22]);
    }
}
