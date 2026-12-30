//! Voiceover recording (§11): captures microphone audio via `cpal` (when the
//! `output` feature is active) and writes standard 48 kHz 16-bit PCM WAV files.

use crate::CHANNELS;
#[cfg(not(feature = "output"))]
use crate::RATE;
use cl_core::Time;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

fn wav_header(sample_rate: u32, channels: u16, data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let align = channels * 2;
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&36u32.saturating_add(data_bytes).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM format
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&(sample_rate * u32::from(align)).to_le_bytes());
    h[32..34].copy_from_slice(&align.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes()); // bits per sample
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// A 16-bit PCM WAV written as the sound comes in, so that a long take needs
/// no memory and is on disk if the app dies.
#[derive(Debug)]
struct WavWriter {
    file: std::fs::File,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
}

impl WavWriter {
    fn create(path: &Path, sample_rate: u32, channels: u16) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::fs::File::create(path)?;
        file.write_all(&wav_header(sample_rate, channels, 0))?;
        Ok(Self { file, sample_rate, channels, data_bytes: 0 })
    }

    fn push(&mut self, samples: &[f32]) -> std::io::Result<()> {
        let mut buf = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            buf.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes());
        }
        self.file.write_all(&buf)?;
        self.data_bytes = self.data_bytes.saturating_add(buf.len() as u32);
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<u64> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&wav_header(self.sample_rate, self.channels, self.data_bytes))?;
        self.file.sync_all()?;
        Ok(u64::from(self.data_bytes) / 2 / u64::from(self.channels))
    }
}

/// Writes interleaved f32 audio (clamped to `[-1, 1]`) as 16-bit PCM WAV.
pub fn write_wav_i16(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) -> std::io::Result<()> {
    let mut w = WavWriter::create(path, sample_rate, channels)?;
    w.push(samples)?;
    w.finish().map(|_| ())
}

/// What the input callback and the recorder share.
#[derive(Debug, Default)]
pub struct Capture {
    samples: Mutex<Vec<f32>>,
    /// Highest level since it was last read, per side.
    peaks: [AtomicU32; 2],
    on: AtomicBool,
    /// When the first kept sample was in the air.
    first: Mutex<Option<Instant>>,
    stop: AtomicBool,
}

impl Capture {
    /// Takes stereo frames whose first one was captured at `at`.
    pub fn take(&self, frames: impl Iterator<Item = [f32; 2]>, at: Instant) {
        let on = self.on.load(Ordering::Acquire);
        let mut peak = [0.0f32; 2];
        let mut buf = if on { self.samples.lock().ok() } else { None };
        if on && let Ok(mut f) = self.first.lock() {
            f.get_or_insert(at);
        }
        for f in frames {
            for side in 0..2 {
                peak[side] = peak[side].max(f[side].abs());
            }
            if let Some(b) = buf.as_mut() {
                b.extend_from_slice(&f);
            }
        }
        for (store, p) in self.peaks.iter().zip(peak) {
            // Bits of positive floats sort like the floats.
            store.fetch_max(p.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// An open microphone. It shows its level at once and keeps the sound only
/// between [`VoiceRecorder::begin`] and [`VoiceRecorder::finish`].
#[derive(Debug)]
pub struct VoiceRecorder {
    shared: Arc<Capture>,
    sample_rate: u32,
    handle: Option<std::thread::JoinHandle<()>>,
    take: Option<Take>,
}

#[derive(Debug)]
struct Take {
    path: PathBuf,
    /// Tells the writer to end.
    end: std::sync::mpsc::Sender<()>,
    writer: std::thread::JoinHandle<std::io::Result<u64>>,
}

impl VoiceRecorder {
    /// Opens `device` (or the default input device).
    /// When compiled without the `output` feature, hears silence at 48 kHz so
    /// headless tests can exercise the full recording lifecycle.
    pub fn open(device: Option<&str>) -> Result<Self, RecordError> {
        let shared = Arc::new(Capture::default());
        #[cfg(feature = "output")]
        {
            let (sample_rate, handle) =
                crate::device::start_input(device, shared.clone()).map_err(|e| RecordError::Device(e.to_string()))?;
            Ok(Self { shared, sample_rate, handle: Some(handle), take: None })
        }
        #[cfg(not(feature = "output"))]
        {
            let _ = device;
            let s = shared.clone();
            let handle = std::thread::Builder::new()
                .name("audio-rec-null".into())
                .spawn(move || {
                    while !s.stopped() {
                        s.take(std::iter::repeat_n([0.0; 2], RATE as usize / 50), Instant::now());
                        std::thread::sleep(Duration::from_millis(20));
                    }
                })
                .map_err(|e| RecordError::Device(e.to_string()))?;
            Ok(Self { shared, sample_rate: RATE, handle: Some(handle), take: None })
        }
    }

    /// Highest input level of each side since the last call, in `[0, 1]`.
    pub fn peaks(&self) -> [f32; 2] {
        [0, 1].map(|i| f32::from_bits(self.shared.peaks[i].swap(0, Ordering::Relaxed)))
    }

    pub fn recording(&self) -> bool {
        self.take.is_some()
    }

    /// When the first sample of the running take was in the air.
    pub fn first_at(&self) -> Option<Instant> {
        self.shared.first.lock().ok().and_then(|f| *f)
    }

    /// Starts keeping the sound, in a WAV file at `path`.
    pub fn begin(&mut self, path: PathBuf) -> Result<(), RecordError> {
        let mut w = WavWriter::create(&path, self.sample_rate, CHANNELS as u16)?;
        if let Ok(mut s) = self.shared.samples.lock() {
            s.clear();
        }
        if let Ok(mut f) = self.shared.first.lock() {
            *f = None;
        }
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let shared = self.shared.clone();
        let writer = std::thread::Builder::new().name("audio-rec-file".into()).spawn(move || {
            loop {
                let last = !matches!(
                    ended.recv_timeout(Duration::from_millis(100)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                );
                let got = shared.samples.lock().map_or_default(|mut s| std::mem::take(&mut *s));
                w.push(&got)?;
                if last {
                    return w.finish();
                }
            }
        })?;
        self.take = Some(Take { path, end, writer });
        self.shared.on.store(true, Ordering::Release);
        Ok(())
    }

    /// Ends the take. Returns the file and its length.
    pub fn finish(&mut self) -> Result<Option<(PathBuf, Time)>, RecordError> {
        self.shared.on.store(false, Ordering::Release);
        let Some(t) = self.take.take() else { return Ok(None) };
        let _ = t.end.send(());
        let frames = t.writer.join().map_err(|_| RecordError::Device("the recording thread failed".into()))??;
        Ok(Some((t.path, Time::from_samples(frames as i64, self.sample_rate))))
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        let _ = self.finish();
        self.shared.stop.store(true, Ordering::Release);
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

    #[test]
    fn keeps_only_the_take() {
        let dir = std::env::temp_dir().join(format!("cl-take-test-{}", std::process::id()));
        let shared = Arc::new(Capture::default());
        let mut r = VoiceRecorder { shared: shared.clone(), sample_rate: 48_000, handle: None, take: None };
        let t = Instant::now();
        let tone = |v: f32, n: usize| std::iter::repeat_n([v, v / 2.0], n);
        shared.take(tone(0.9, 480), t);
        assert_eq!(r.peaks(), [0.9, 0.45]);
        assert_eq!(r.peaks(), [0.0, 0.0], "a peak is shown once");
        r.begin(dir.join("a.wav")).unwrap();
        shared.take(tone(0.5, 48_000), t);
        shared.take(tone(0.25, 48_000), t + Duration::from_secs(1));
        assert_eq!(r.first_at(), Some(t));
        let (path, len) = r.finish().unwrap().unwrap();
        shared.take(tone(0.9, 480), t);
        assert_eq!(len, Time::from_secs(2));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 2 * 48_000 * 4);
        assert_eq!(bytes[40..44], (2u32 * 48_000 * 4).to_le_bytes());
        assert_eq!(i16::from_le_bytes([bytes[44], bytes[45]]), 16_384);
        // The next take starts empty.
        r.begin(dir.join("b.wav")).unwrap();
        assert_eq!(r.finish().unwrap().unwrap().1, Time::ZERO);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
