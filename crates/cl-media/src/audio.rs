//! Audio decoding to interleaved f32 stereo PCM via the ffmpeg CLI.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use cl_core::Time;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};

pub const CHANNELS: usize = 2;

fn spawn(path: &Path, start: Time, rate: u32, channels: usize) -> Result<Child> {
    let mut c = ffmpeg();
    if start > Time::ZERO {
        c.arg("-ss").arg(format!("{:.6}", start.as_secs_f64()));
    }
    c.arg("-i")
        .arg(path)
        .args(["-vn", "-sn", "-ac"])
        .arg(channels.to_string())
        .arg("-ar")
        .arg(rate.to_string())
        .args(["-f", "f32le", "pipe:1"]);
    c.stdout(Stdio::piped()).stderr(Stdio::null());
    c.spawn().map_err(|e| MediaError::Tool(e.to_string()))
}

/// Decodes `[start, start+dur)` (or to the end) of audio stream `stream` as
/// interleaved stereo f32.
pub fn decode_range(path: &Path, stream: u32, start: Time, dur: Option<Time>, rate: u32) -> Result<Vec<f32>> {
    let mut c = ffmpeg();
    if start > Time::ZERO {
        c.arg("-ss").arg(format!("{:.6}", start.as_secs_f64()));
    }
    c.arg("-i").arg(path);
    if let Some(d) = dur {
        c.arg("-t").arg(format!("{:.6}", d.as_secs_f64()));
    }
    c.args(["-map", &format!("0:a:{stream}")]);
    c.args(["-vn", "-sn", "-ac", "2", "-ar"]).arg(rate.to_string()).args(["-f", "f32le", "pipe:1"]);
    let out = crate::cli::run(c)?;
    Ok(out.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

/// Extracts the audio stream of `src` to a stereo 48 kHz 16-bit PCM WAV file.
pub fn extract_audio_to_wav(src: &Path, dst: &Path) -> Result<()> {
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut c = ffmpeg();
    c.arg("-i").arg(src).args(["-vn", "-sn", "-ac", "2", "-ar", "48000", "-c:a", "pcm_s16le"]).arg(dst);
    let _ = crate::cli::run(c)?;
    Ok(())
}

/// Sequential PCM reader that re-spawns ffmpeg on seeks (playback streaming).
#[derive(Debug)]
pub struct PcmStream {
    path: PathBuf,
    rate: u32,
    child: Option<Child>,
    stdout: Option<ChildStdout>,
    /// Next sample frame index that a read will return.
    pos: i64,
    eof: bool,
}

impl PcmStream {
    pub fn new(path: &Path, rate: u32) -> Self {
        Self { path: path.to_path_buf(), rate, child: None, stdout: None, pos: -1, eof: false }
    }

    fn respawn(&mut self, frame: i64) -> Result<()> {
        self.kill();
        let mut child = spawn(&self.path, Time::from_samples(frame.max(0), self.rate), self.rate, CHANNELS)?;
        self.stdout = child.stdout.take();
        self.child = Some(child);
        self.pos = frame.max(0);
        self.eof = false;
        Ok(())
    }

    fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.stdout = None;
    }

    /// Fills `out` (interleaved stereo) starting at sample frame `frame`.
    /// Returns frames written (fewer at end of stream; the rest is zeroed).
    pub fn read_at(&mut self, frame: i64, out: &mut [f32]) -> Result<usize> {
        let want = out.len() / CHANNELS;
        if frame != self.pos || self.stdout.is_none() {
            let gap = frame - self.pos;
            if self.stdout.is_some() && gap > 0 && gap < i64::from(self.rate) / 2 {
                // Small forward gap: skip.
                let mut skip = vec![0f32; gap as usize * CHANNELS];
                self.read_raw(&mut skip)?;
            } else {
                self.respawn(frame)?;
            }
        }
        let n = self.read_raw(out)?;
        for v in &mut out[n * CHANNELS..] {
            *v = 0.0;
        }
        let _ = want;
        Ok(n)
    }

    fn read_raw(&mut self, out: &mut [f32]) -> Result<usize> {
        let Some(so) = self.stdout.as_mut() else { return Ok(0) };
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(out);
        let mut filled = 0;
        while filled < bytes.len() && !self.eof {
            match so.read(&mut bytes[filled..]) {
                Ok(0) => self.eof = true,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        let frames = filled / 4 / CHANNELS;
        self.pos += frames as i64;
        Ok(frames)
    }
}

impl Drop for PcmStream {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Envelope rate for [`onset_envelope`] (samples per second).
pub const ENVELOPE_RATE: u32 = 100;

/// Loudness-onset envelope at [`ENVELOPE_RATE`] (for multicam audio sync):
/// half-wave rectified derivative of log RMS energy per 10 ms window. Gain
/// and microphone coloring differences between cameras mostly cancel out.
pub fn onset_envelope(path: &Path) -> Result<Vec<f32>> {
    const SR: u32 = 8000;
    let mut c = ffmpeg();
    c.arg("-i").arg(path).args(["-vn", "-sn", "-ac", "1", "-ar"]).arg(SR.to_string()).args(["-f", "f32le", "pipe:1"]);
    let out = crate::cli::run(c)?;
    let pcm: Vec<f32> = out.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let win = (SR / ENVELOPE_RATE) as usize;
    let energy: Vec<f32> =
        pcm.chunks(win).map(|w| (w.iter().map(|x| x * x).sum::<f32>() / w.len().max(1) as f32 + 1e-9).ln()).collect();
    let mut env = Vec::with_capacity(energy.len());
    env.push(0.0);
    for w in energy.windows(2) {
        env.push((w[1] - w[0]).max(0.0));
    }
    Ok(env)
}
