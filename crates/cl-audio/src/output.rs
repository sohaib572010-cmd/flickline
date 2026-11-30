//! Real-time output plumbing (ADR-0011): a mixer thread fills a lock-free
//! SPSC ring (`rtrb`) that the device callback drains without allocating
//! or locking. The device itself (cpal) is behind the `output` feature;
//! [`NullDevice`] consumes at real-time rate for headless runs and tests.

use crate::{CHANNELS, RATE};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Shared playback clock: samples consumed by the device.
#[derive(Debug, Default)]
pub struct AudioClock {
    played: AtomicU64,
    underruns: AtomicU64,
    /// While set, the device callback discards queued samples and outputs
    /// silence (stop/seek without waiting for the ring to play out).
    flushing: AtomicBool,
    /// Output latency reported by the device (µs), for A/V sync.
    latency_us: AtomicU64,
}

impl AudioClock {
    /// Starts discarding queued audio (RT-safe: one atomic store).
    pub fn begin_flush(&self) {
        self.flushing.store(true, Ordering::Release);
    }

    /// Resumes normal output.
    pub fn end_flush(&self) {
        self.flushing.store(false, Ordering::Release);
    }

    pub fn is_flushing(&self) -> bool {
        self.flushing.load(Ordering::Acquire)
    }

    pub fn latency_us(&self) -> u64 {
        self.latency_us.load(Ordering::Relaxed)
    }

    pub fn set_latency_us(&self, us: u64) {
        self.latency_us.store(us, Ordering::Relaxed);
    }

    pub fn played_frames(&self) -> u64 {
        self.played.load(Ordering::Acquire)
    }

    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }
}

/// Producer half used by the mixer thread.
pub struct RingProducer {
    inner: rtrb::Producer<f32>,
}

impl std::fmt::Debug for RingProducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingProducer").field("free", &self.inner.slots()).finish()
    }
}

impl RingProducer {
    /// Free slots (samples).
    pub fn free(&self) -> usize {
        self.inner.slots()
    }

    /// Ring capacity (samples).
    pub fn capacity(&self) -> usize {
        self.inner.buffer().capacity()
    }

    /// True when the consumer has drained everything.
    pub fn is_empty(&self) -> bool {
        self.inner.slots() == self.capacity()
    }

    /// Pushes as many samples as fit; returns how many were written.
    pub fn push(&mut self, data: &[f32]) -> usize {
        let n = data.len().min(self.inner.slots());
        if n == 0 {
            return 0;
        }
        if let Ok(mut chunk) = self.inner.write_chunk(n) {
            let (a, b) = chunk.as_mut_slices();
            a.copy_from_slice(&data[..a.len()]);
            b.copy_from_slice(&data[a.len()..a.len() + b.len()]);
            chunk.commit_all();
            return n;
        }
        0
    }
}

/// Consumer half used by the device callback (real-time safe).
pub struct RingConsumer {
    inner: rtrb::Consumer<f32>,
    clock: Arc<AudioClock>,
}

impl std::fmt::Debug for RingConsumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingConsumer").finish_non_exhaustive()
    }
}

impl RingConsumer {
    /// The clock this consumer advances.
    pub fn clock(&self) -> Arc<AudioClock> {
        self.clock.clone()
    }

    /// Fills `out`, zero-padding on underrun. No allocation, no locks.
    pub fn fill(&mut self, out: &mut [f32]) {
        if self.clock.flushing.load(Ordering::Acquire) {
            let n = self.inner.slots();
            if n > 0
                && let Ok(chunk) = self.inner.read_chunk(n)
            {
                chunk.commit_all();
            }
            out.fill(0.0);
            self.clock.played.fetch_add((out.len() / CHANNELS) as u64, Ordering::Release);
            return;
        }
        let avail = self.inner.slots().min(out.len());
        let mut written = 0;
        if avail > 0
            && let Ok(chunk) = self.inner.read_chunk(avail)
        {
            let (a, b) = chunk.as_slices();
            out[..a.len()].copy_from_slice(a);
            out[a.len()..a.len() + b.len()].copy_from_slice(b);
            written = a.len() + b.len();
            chunk.commit_all();
        }
        if written < out.len() {
            out[written..].fill(0.0);
            self.clock.underruns.fetch_add(1, Ordering::Relaxed);
        }
        // Only audible frames advance the clock. On an underrun (the mixer
        // fell behind) the clock holds, so the video waits for the audio
        // instead of the audio ending up permanently behind the picture.
        self.clock.played.fetch_add((written / CHANNELS) as u64, Ordering::Release);
    }
}

/// Creates a ring of `ms` milliseconds of stereo audio.
pub fn ring(ms: u32) -> (RingProducer, RingConsumer, Arc<AudioClock>) {
    let cap = (RATE as usize * CHANNELS * ms as usize / 1000).max(1024);
    let (p, c) = rtrb::RingBuffer::new(cap);
    let clock = Arc::new(AudioClock::default());
    (RingProducer { inner: p }, RingConsumer { inner: c, clock: clock.clone() }, clock)
}

/// A running output device that drains a [`RingConsumer`].
pub trait OutputDevice: Send + std::fmt::Debug {
    /// Human-readable device name.
    fn name(&self) -> String;
}

/// An opened output: the producer side of its ring, the shared clock and the
/// device that drains the ring.
#[derive(Debug)]
pub struct Output {
    pub producer: RingProducer,
    pub clock: Arc<AudioClock>,
    pub device: Box<dyn OutputDevice>,
}

/// Opens the output device with a ring of `ring_ms`. With the `output` feature
/// this is the cpal device named `name` (or the default); otherwise, or if the
/// device cannot be opened, a [`NullDevice`] that consumes at real-time rate so
/// the audio clock still advances.
pub fn open_output(ring_ms: u32, name: Option<&str>) -> Output {
    #[cfg(feature = "output")]
    {
        match crate::device::CpalDevice::start(ring_ms, name) {
            Ok((device, producer, clock)) => return Output { producer, clock, device: Box::new(device) },
            Err(e) => tracing::warn!(%e, "audio output unavailable, using the null device"),
        }
    }
    let _ = name;
    let (producer, consumer, clock) = ring(ring_ms);
    Output { producer, clock, device: Box::new(NullDevice::start(consumer)) }
}

/// Lists output device names (empty without the `output` feature).
pub fn output_devices() -> Vec<String> {
    #[cfg(feature = "output")]
    {
        crate::device::output_device_names()
    }
    #[cfg(not(feature = "output"))]
    {
        Vec::new()
    }
}

impl OutputDevice for NullDevice {
    fn name(&self) -> String {
        "Null output".into()
    }
}

/// Headless device: drains the ring in 10 ms periods at real-time rate.
#[derive(Debug)]
pub struct NullDevice {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl NullDevice {
    pub fn start(mut consumer: RingConsumer) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let handle = std::thread::Builder::new()
            .name("audio-null".into())
            .spawn(move || {
                let period = RATE as usize / 100;
                let mut buf = vec![0.0f32; period * CHANNELS];
                let start = Instant::now();
                let mut n: u64 = 0;
                while !s2.load(Ordering::Relaxed) {
                    consumer.fill(&mut buf);
                    n += 1;
                    let due = start + Duration::from_millis(n * 10);
                    if let Some(d) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(d);
                    }
                }
            })
            .ok();
        Self { stop, handle }
    }
}

impl Drop for NullDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_roundtrip_and_underrun() {
        let (mut p, mut c, clock) = ring(50);
        let data: Vec<f32> = (0..960).map(|i| i as f32).collect();
        assert_eq!(p.push(&data), 960);
        let mut out = vec![0.0; 960];
        c.fill(&mut out);
        assert_eq!(out, data);
        assert_eq!(clock.played_frames(), 480);
        c.fill(&mut out);
        assert_eq!(clock.underruns(), 1);
        assert!(out.iter().all(|v| *v == 0.0));
        assert_eq!(clock.played_frames(), 480, "underrun silence does not advance the clock");
        p.push(&data[..480]);
        c.fill(&mut out);
        assert_eq!(clock.played_frames(), 720, "a partial block advances by what was played");
    }

    #[test]
    fn flush_discards_queued_audio_and_keeps_clock_running() {
        let (mut p, mut c, clock) = ring(50);
        assert!(p.is_empty());
        p.push(&[0.5; 960]);
        assert!(!p.is_empty());
        clock.begin_flush();
        let mut out = vec![1.0; 480];
        c.fill(&mut out);
        assert!(out.iter().all(|v| *v == 0.0));
        assert!(p.is_empty(), "flush drains the ring");
        assert_eq!(clock.underruns(), 0);
        assert_eq!(clock.played_frames(), 240);
        clock.end_flush();
        p.push(&[0.25; 480]);
        c.fill(&mut out);
        assert!(out.iter().all(|v| *v == 0.25));
    }

    #[test]
    fn null_device_consumes_in_real_time() {
        let (mut p, c, clock) = ring(500);
        p.push(&vec![0.1; 48_000]);
        let dev = NullDevice::start(c);
        std::thread::sleep(Duration::from_millis(200));
        drop(dev);
        let played = clock.played_frames();
        assert!((7_000..=12_500).contains(&played), "{played}");
    }
}
