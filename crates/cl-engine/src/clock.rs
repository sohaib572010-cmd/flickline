//! Playback clocks: audio-device driven, monotonic fallback, and a fake clock
//! for deterministic tests (§12).

use cl_audio::output::AudioClock;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Instant;

/// Elapsed playback time in microseconds since `start()`.
pub trait Clock: Send + Sync {
    fn now_us(&self) -> i64;
}

/// Wall clock.
#[derive(Debug)]
pub struct Monotonic(Instant);

impl Monotonic {
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Default for Monotonic {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for Monotonic {
    fn now_us(&self) -> i64 {
        self.0.elapsed().as_micros() as i64
    }
}

/// Audio-device clock: frames consumed by the device minus output latency.
#[derive(Debug)]
pub struct DeviceClock {
    pub audio: Arc<AudioClock>,
    pub start_frames: u64,
    pub latency_us: i64,
}

impl Clock for DeviceClock {
    fn now_us(&self) -> i64 {
        let frames = self.audio.played_frames().saturating_sub(self.start_frames);
        (frames as i64 * 1_000_000 / i64::from(cl_audio::RATE) - self.latency_us).max(0)
    }
}

/// Manually advanced clock for tests.
#[derive(Debug, Default)]
pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn advance_us(&self, us: i64) {
        self.0.fetch_add(us, Ordering::AcqRel);
    }
}

impl Clock for FakeClock {
    fn now_us(&self) -> i64 {
        self.0.load(Ordering::Acquire)
    }
}
