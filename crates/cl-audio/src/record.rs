//! Voiceover recording (§11): captures microphone audio via `cpal` (when the
//! `output` feature is active) and writes standard 48 kHz 16-bit PCM WAV files.

use crate::{CHANNELS, RATE};
use cl_core::Time;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("no audio input device available")]
    NoDevice,
    #[error("audio input error: {0}")]
    Device(String),
    #[error("failed to write recording: {0}")]
    Io(#[from] std::io::Error),
}

/// Lists available audio input device names (empty without the `output` feature).
pub fn input_devices() -> Vec<String> {
    #[cfg(feature = "output")]
    {
        crate::device::input_device_names()
    }
    #[cfg(not(feature = "output"))]
    {
        Vec::new()
    }
}

/// Writes interleaved f32 audio (clamped to `[-1, 1]`) as 16-bit PCM WAV.
pub fn write_wav_i16(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_size.to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&channels.to_le_bytes())?;
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&byte_rate.to_le_bytes())?;
    f.write_all(&block_align.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;
    let mut buf = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        buf.extend_from_slice(&q.to_le_bytes());
    }
    f.write_all(&buf)?;
    f.sync_all()?;
    Ok(())
}

/// Active voiceover capture session.
#[derive(Debug)]
pub struct VoiceRecorder {
    samples: Arc<Mutex<Vec<f32>>>,
    peak_bits: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    sample_rate: u32,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl VoiceRecorder {
    /// Starts recording from `device` (or the default input device).
    /// When compiled without the `output` feature, records silent frames at
    /// 48 kHz so headless tests can exercise the full recording lifecycle.
    pub fn start(device: Option<&str>) -> Result<Self, RecordError> {
        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(RATE as usize * CHANNELS * 10)));
        let peak_bits = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        #[cfg(feature = "output")]
        {
            match crate::device::start_input(device, samples.clone(), peak_bits.clone(), stop.clone()) {
                Ok((sample_rate, handle)) => Ok(Self { samples, peak_bits, stop, sample_rate, handle: Some(handle) }),
                Err(e) => Err(RecordError::Device(e.to_string())),
            }
        }
        #[cfg(not(feature = "output"))]
        {
            let _ = device;
            let s2 = samples.clone();
            let stop2 = stop.clone();
            let handle = std::thread::Builder::new()
                .name("audio-rec-null".into())
                .spawn(move || {
                    let chunk = vec![0.0f32; (RATE as usize / 50) * CHANNELS];
                    while !stop2.load(Ordering::Relaxed) {
                        if let Ok(mut buf) = s2.lock() {
                            buf.extend_from_slice(&chunk);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                })
                .map_err(|e| RecordError::Device(e.to_string()))?;
            Ok(Self { samples, peak_bits, stop, sample_rate: RATE, handle: Some(handle) })
        }
    }

    /// Current live input peak level in `[0, 1]`.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Relaxed))
    }

    /// Stops recording and writes a stereo 16-bit WAV to `dst`.
    /// Returns `(dst, duration)`.
    pub fn stop(mut self, dst: PathBuf) -> Result<(PathBuf, Time), RecordError> {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
        let captured = self.samples.lock().map_or_else(|_| Vec::new(), |mut g| std::mem::take(&mut *g));
        let frames = captured.len() / CHANNELS;
        write_wav_i16(&dst, self.sample_rate, CHANNELS as u16, &captured)?;
        let dur = Time::from_samples(frames as i64, self.sample_rate);
        Ok((dst, dur))
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_wav_header() {
        let dir = std::env::temp_dir().join(format!("cl-wav-test-{}", std::process::id()));
        let path = dir.join("tone.wav");
        let samples = vec![0.0f32, 0.5, -0.5, 1.0, -1.0, 0.0];
        write_wav_i16(&path, 48_000, 2, &samples).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + samples.len() * 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
