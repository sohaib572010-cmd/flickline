//! Real-time audio playback (PLAN §11, §12).
//!
//! A mixer thread renders the timeline in 512-frame blocks into the output
//! ring ~100 ms ahead of the device (ADR-0011). The device's consumed-frame
//! count is the master clock: [`AudioPlayer::clock`] hands the video scheduler
//! a [`Clock`] that reads it, so video frames are presented against what is
//! actually audible.
//!
//! Every `play` bumps an *epoch*. A clock built for epoch `e` reads zero until
//! the mixer has flushed stale audio and started epoch `e`, so a seek during
//! playback can never make video race ahead on the previous run's clock.

use crate::clock::Clock;
use cl_audio::loudness::{LiveLoudness, Loudness};
use cl_audio::mixer::{Mixer, PcmSource, TrackLevel};
use cl_audio::output::{AudioClock, Output, RingProducer, open_output};
use cl_audio::{CHANNELS, RATE};
use cl_core::Time;
use cl_model::Project;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Master levels (linear 0..1+), loudness (LUFS) and the levels of the tracks.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeterLevels {
    pub peak_l: f32,
    pub peak_r: f32,
    pub rms_l: f32,
    pub rms_r: f32,
    pub momentary: Option<f32>,
    pub short_term: Option<f32>,
    pub integrated: Option<f32>,
    pub tracks: Vec<TrackLevel>,
}

/// Mixer block (frames).
pub const BLOCK: usize = 512;
/// Target ring fill during playback.
const TARGET_MS: i64 = 100;
/// Target ring fill in samples.
const TARGET_SAMPLES: usize = (RATE as i64 * TARGET_MS / 1000) as usize * CHANNELS;
/// Ring capacity.
const RING_MS: u32 = 250;
/// Scrub grain length (PLAN §11: 40 ms grains while dragging the playhead).
const GRAIN_MS: i64 = 40;
/// Fade applied to grain edges to avoid clicks.
const GRAIN_FADE: usize = 96;
/// How far ahead of the play position PCM decoding is started.
const PREFETCH_MS: i64 = 3000;
/// How often the prefetch window is re-scanned during playback.
const PREFETCH_EVERY: Duration = Duration::from_millis(250);

enum Msg {
    Project(Arc<Project>),
    Play {
        at: Time,
        rate: f32,
        epoch: u64,
    },
    Stop,
    Scrub {
        at: Time,
    },
    /// Paused playhead moved: warm the PCM cache so `Play` starts at once.
    Cue {
        at: Time,
    },
    SwitchDevice(Option<String>),
    Shutdown,
}

#[derive(Debug, Default)]
struct Shared {
    /// Epoch requested by the most recent `play` (caller thread).
    requested: AtomicU64,
    /// Epoch the mixer is currently playing (0 = stopped).
    started: AtomicU64,
    /// Device frame count when the current epoch's first sample was queued.
    start_frames: AtomicU64,
    /// Timeline position (flicks) of the current epoch's first sample.
    start_pos: AtomicI64,
    /// Playback rate × 1000 for the current epoch.
    rate_milli: AtomicI64,
    scrub_enabled: AtomicBool,
    peak_l: AtomicU32,
    peak_r: AtomicU32,
    rms_l: AtomicU32,
    rms_r: AtomicU32,
    tracks: std::sync::Mutex<(Loudness, Vec<TrackLevel>)>,
}

impl Shared {
    fn store_meters(&self, buf: &[f32]) {
        let ([pl, pr], [rl, rr]) = cl_audio::mixer::levels(buf);
        self.peak_l.store(pl.to_bits(), Ordering::Relaxed);
        self.peak_r.store(pr.to_bits(), Ordering::Relaxed);
        self.rms_l.store(rl.to_bits(), Ordering::Relaxed);
        self.rms_r.store(rr.to_bits(), Ordering::Relaxed);
    }

    fn clear_meters(&self) {
        self.peak_l.store(0, Ordering::Relaxed);
        self.peak_r.store(0, Ordering::Relaxed);
        self.rms_l.store(0, Ordering::Relaxed);
        self.rms_r.store(0, Ordering::Relaxed);
        if let Ok(mut t) = self.tracks.lock() {
            t.1.clear();
        }
    }

    fn meters(&self) -> MeterLevels {
        let (loud, tracks) = self.tracks.lock().map_or_default(|t| t.clone());
        MeterLevels {
            momentary: loud.momentary,
            short_term: loud.short_term,
            integrated: loud.integrated,
            tracks,
            peak_l: f32::from_bits(self.peak_l.load(Ordering::Relaxed)),
            peak_r: f32::from_bits(self.peak_r.load(Ordering::Relaxed)),
            rms_l: f32::from_bits(self.rms_l.load(Ordering::Relaxed)),
            rms_r: f32::from_bits(self.rms_r.load(Ordering::Relaxed)),
        }
    }
}

/// Handle to the audio mixer thread and output device.
pub struct AudioPlayer {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    clock: Arc<std::sync::Mutex<Arc<AudioClock>>>,
    device_name: Arc<std::sync::Mutex<String>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for AudioPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioPlayer").field("device", &self.device_name()).finish_non_exhaustive()
    }
}

/// Clock bound to one playback epoch (see module docs).
#[derive(Debug)]
pub struct EpochClock {
    shared: Arc<Shared>,
    audio: Arc<AudioClock>,
    epoch: u64,
}

impl Clock for EpochClock {
    fn now_us(&self) -> i64 {
        if self.shared.started.load(Ordering::Acquire) != self.epoch {
            return 0;
        }
        let start = self.shared.start_frames.load(Ordering::Acquire);
        let frames = self.audio.played_frames().saturating_sub(start) as i64;
        let latency = self.audio.latency_us() as i64;
        (frames * 1_000_000 / i64::from(RATE) - latency).max(0)
    }
}

struct Worker {
    rx: Receiver<Msg>,
    shared: Arc<Shared>,
    clock: Arc<AudioClock>,
    clock_slot: Arc<std::sync::Mutex<Arc<AudioClock>>>,
    device_name: Arc<std::sync::Mutex<String>>,
    device: Box<dyn cl_audio::output::OutputDevice>,
    producer: RingProducer,
    mixer: Mixer,
    pcm: Arc<dyn PcmSource>,
    project: Arc<Project>,
    /// Next timeline sample to render and the playback rate.
    playing: Option<(i64, f32)>,
    /// Buffered stretched audio for non-1× forward shuttle (up to 2×).
    shuttle_buf: Vec<f32>,
    shuttle_pos: usize,
    /// When the current scrub grain has played out.
    grain_until: Option<Instant>,
    /// Signature of the project's media (ids + paths); the chunk cache is
    /// only invalidated when it changes.
    media_sig: u64,
    last_prefetch: Option<Instant>,
    loudness: LiveLoudness,
    blocks: u32,
}

fn media_signature(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (id, a) in &p.media {
        id.hash(&mut h);
        a.path.hash(&mut h);
    }
    h.finish()
}

impl Worker {
    /// Waits (bounded) until the device discarded everything queued.
    fn drain(&mut self) {
        self.clock.begin_flush();
        let deadline = Instant::now() + Duration::from_millis(500);
        while !self.producer.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn handle(&mut self, m: Msg) -> bool {
        match m {
            Msg::Project(p) => {
                // Processed chunks are keyed by everything that shapes them
                // (clip id, source range, speed, voice FX), so edits such as
                // volume, pan, mute or moves need no invalidation. Only a
                // media change (relink/replace) can make cached audio stale.
                let sig = media_signature(&p);
                if sig != self.media_sig {
                    self.media_sig = sig;
                    self.mixer.clear_cache();
                }
                self.project = p;
                self.last_prefetch = None;
            }
            Msg::Play { at, rate, epoch } => {
                self.drain();
                self.grain_until = None;
                self.shuttle_buf.clear();
                self.shuttle_pos = 0;
                let pos = at.to_samples(RATE);
                self.playing = Some((pos, rate));
                self.loudness = LiveLoudness::default();
                self.prefetch(pos);
                // Pre-roll: render the first ~100 ms *before* the epoch clock
                // starts, so a slow first PCM decode delays the start of both
                // audio and video instead of putting audio behind the picture.
                let mut pre = Vec::with_capacity(TARGET_SAMPLES + BLOCK * CHANNELS);
                while pre.len() < TARGET_SAMPLES {
                    let b = self.next_block();
                    if b.is_empty() {
                        break;
                    }
                    pre.extend_from_slice(&b);
                }
                self.shared.start_pos.store(at.0, Ordering::Release);
                self.shared.rate_milli.store((f64::from(rate) * 1000.0).round() as i64, Ordering::Release);
                self.shared.start_frames.store(self.clock.played_frames(), Ordering::Release);
                self.shared.started.store(epoch, Ordering::Release);
                self.clock.end_flush();
                self.producer.push(&pre);
                self.fill();
            }
            Msg::Stop => {
                self.playing = None;
                self.shuttle_buf.clear();
                self.shuttle_pos = 0;
                self.shared.started.store(0, Ordering::Release);
                self.shared.clear_meters();
                self.clock.begin_flush();
            }
            Msg::Scrub { at } => {
                if self.playing.is_none() && self.shared.scrub_enabled.load(Ordering::Relaxed) {
                    self.drain();
                    self.clock.end_flush();
                    let n = (RATE as i64 * GRAIN_MS / 1000) as usize;
                    let mut g = self.mixer.render(&self.project, at.to_samples(RATE), n, self.pcm.as_ref());
                    fade_edges(&mut g, GRAIN_FADE);
                    self.producer.push(&g);
                    self.grain_until = Some(Instant::now() + Duration::from_millis(GRAIN_MS as u64 + 20));
                }
            }
            Msg::Cue { at } => {
                if self.playing.is_none() {
                    let frames = (RATE as i64 * PREFETCH_MS / 1000) as usize;
                    self.mixer.prefetch(&self.project, at.to_samples(RATE), frames, self.pcm.as_ref());
                }
            }
            Msg::SwitchDevice(name) => {
                self.playing = None;
                self.shuttle_buf.clear();
                self.shuttle_pos = 0;
                self.shared.started.store(0, Ordering::Release);
                self.shared.clear_meters();
                self.clock.begin_flush();
                let Output { producer, clock, device } = open_output(RING_MS, name.as_deref());
                clock.begin_flush();
                if let Ok(mut dn) = self.device_name.lock() {
                    *dn = device.name();
                }
                if let Ok(mut cs) = self.clock_slot.lock() {
                    *cs = clock.clone();
                }
                self.producer = producer;
                self.clock = clock;
                self.device = device;
            }
            Msg::Shutdown => return false,
        }
        true
    }

    /// Starts background PCM decodes for the audio after `pos`.
    fn prefetch(&mut self, pos: i64) {
        self.last_prefetch = Some(Instant::now());
        let frames = (RATE as i64 * PREFETCH_MS / 1000) as usize;
        self.mixer.prefetch(&self.project, pos, frames, self.pcm.as_ref());
    }

    /// Tops the ring up to the target fill.
    fn fill(&mut self) {
        let Some((pos, _)) = self.playing else { return };
        if self.last_prefetch.is_none_or(|t| t.elapsed() >= PREFETCH_EVERY) {
            self.prefetch(pos);
        }
        let block = BLOCK * CHANNELS;
        while self.producer.capacity() - self.producer.free() < TARGET_SAMPLES && self.producer.free() >= block {
            let buf = self.next_block();
            if buf.is_empty() {
                break;
            }
            self.producer.push(&buf);
        }
    }

    /// Renders the next output block of the current playback and advances.
    fn next_block(&mut self) -> Vec<f32> {
        let block = BLOCK * CHANNELS;
        let Some((mut pos, rate)) = self.playing else { return vec![0.0; block] };
        {
            // PLAN §12: pitch-preserved audio for forward shuttle up to 2×, muted otherwise.
            let buf = if (rate - 1.0).abs() < 1e-3 {
                let b = self.mixer.render(&self.project, pos, BLOCK, self.pcm.as_ref());
                pos += BLOCK as i64;
                b
            } else if rate > 0.0 && rate <= 2.0 + 1e-3 {
                if self.shuttle_pos + block > self.shuttle_buf.len() {
                    const CHUNK_OUT: usize = BLOCK * 4;
                    let src_frames = ((CHUNK_OUT as f64) * f64::from(rate)).round().max(1.0) as usize;
                    let raw = self.mixer.render(&self.project, pos, src_frames, self.pcm.as_ref());
                    pos += src_frames as i64;
                    self.shuttle_buf = cl_audio::stretch::wsola(&raw, CHUNK_OUT);
                    self.shuttle_pos = 0;
                }
                let end = (self.shuttle_pos + block).min(self.shuttle_buf.len());
                let b = self.shuttle_buf[self.shuttle_pos..end].to_vec();
                self.shuttle_pos = end;
                b
            } else {
                pos += ((BLOCK as f64) * f64::from(rate)).round() as i64;
                vec![0.0; block]
            };
            self.shared.store_meters(&buf);
            self.loudness.add(&buf);
            self.blocks = self.blocks.wrapping_add(1);
            // About 30 times a second.
            if self.blocks.is_multiple_of(3)
                && let Ok(mut t) = self.shared.tracks.lock()
            {
                *t = (self.loudness.read(), self.mixer.track_levels());
            }
            self.playing = Some((pos, rate));
            buf
        }
    }

    fn run(mut self) {
        loop {
            match self.rx.recv_timeout(Duration::from_millis(2)) {
                Ok(m) => {
                    let mut batch = vec![m];
                    batch.extend(self.rx.try_iter());
                    // Only the newest scrub grain of a burst is audible; older
                    // ones (each costing a ring drain) are skipped.
                    let last_scrub = batch.iter().rposition(|m| matches!(m, Msg::Scrub { .. }));
                    let last_cue = batch.iter().rposition(|m| matches!(m, Msg::Cue { .. }));
                    for (i, m) in batch.into_iter().enumerate() {
                        if (matches!(m, Msg::Scrub { .. }) && Some(i) != last_scrub)
                            || (matches!(m, Msg::Cue { .. }) && Some(i) != last_cue)
                        {
                            continue;
                        }
                        if !self.handle(m) {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.grain_until.is_some_and(|t| Instant::now() >= t) {
                self.grain_until = None;
                self.clock.begin_flush();
            }
            self.fill();
        }
    }
}

fn fade_edges(buf: &mut [f32], fade: usize) {
    let frames = buf.len() / CHANNELS;
    let fade = fade.min(frames / 2);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        for c in 0..CHANNELS {
            buf[i * CHANNELS + c] *= g;
            buf[(frames - 1 - i) * CHANNELS + c] *= g;
        }
    }
}

impl AudioPlayer {
    /// Opens the output device (`device` name or default; falls back to a
    /// null device) and starts the mixer thread.
    pub fn start(project: Arc<Project>, pcm: Arc<dyn PcmSource>, device: Option<&str>) -> Self {
        Self::with_output(project, pcm, open_output(RING_MS, device))
    }

    /// Starts the mixer on an already opened output (tests).
    pub fn with_output(project: Arc<Project>, pcm: Arc<dyn PcmSource>, out: Output) -> Self {
        let (tx, rx) = unbounded();
        let shared = Arc::new(Shared { scrub_enabled: AtomicBool::new(true), ..Shared::default() });
        let Output { producer, clock, device } = out;
        let device_name = Arc::new(std::sync::Mutex::new(device.name()));
        let clock_slot = Arc::new(std::sync::Mutex::new(clock.clone()));
        clock.begin_flush();
        let worker = Worker {
            rx,
            shared: shared.clone(),
            clock,
            clock_slot: clock_slot.clone(),
            device_name: device_name.clone(),
            device,
            producer,
            mixer: Mixer::new(),
            pcm,
            project,
            playing: None,
            shuttle_buf: Vec::new(),
            shuttle_pos: 0,
            grain_until: None,
            media_sig: 0,
            last_prefetch: None,
            loudness: LiveLoudness::default(),
            blocks: 0,
        };
        let handle = std::thread::Builder::new().name("audio-mixer".into()).spawn(move || worker.run()).ok();
        Self { tx, shared, clock: clock_slot, device_name, handle }
    }

    pub fn device_name(&self) -> String {
        self.device_name.lock().map_or_else(|_| "Default output".into(), |g| g.clone())
    }

    /// Switches the output device at runtime (stops active playback cleanly).
    pub fn switch_device(&self, name: Option<String>) {
        self.shared.requested.fetch_add(1, Ordering::AcqRel);
        let _ = self.tx.send(Msg::SwitchDevice(name));
    }

    pub fn set_project(&self, p: Arc<Project>) {
        let _ = self.tx.send(Msg::Project(p));
    }

    /// Starts (or restarts) playback at `at`. Call before starting video so
    /// the video clock binds to this epoch.
    pub fn play(&self, at: Time, rate: f32) {
        let epoch = self.shared.requested.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Msg::Play { at, rate, epoch });
    }

    pub fn stop(&self) {
        self.shared.requested.fetch_add(1, Ordering::AcqRel);
        let _ = self.tx.send(Msg::Stop);
    }

    /// Plays a short grain at `at` while paused (audio scrubbing).
    pub fn scrub(&self, at: Time) {
        let _ = self.tx.send(Msg::Scrub { at });
    }

    /// Starts decoding the audio at `at` in the background (paused seeks).
    pub fn cue(&self, at: Time) {
        let _ = self.tx.send(Msg::Cue { at });
    }

    pub fn set_scrub_enabled(&self, on: bool) {
        self.shared.scrub_enabled.store(on, Ordering::Relaxed);
    }

    fn current_clock(&self) -> Arc<AudioClock> {
        self.clock.lock().map_or_else(|_| Arc::new(AudioClock::default()), |g| g.clone())
    }

    /// A clock for the epoch of the most recent `play`.
    pub fn clock(&self) -> EpochClock {
        EpochClock {
            shared: self.shared.clone(),
            audio: self.current_clock(),
            epoch: self.shared.requested.load(Ordering::Acquire),
        }
    }

    /// Clock factory for [`crate::Playback::start`].
    pub fn clock_factory(&self) -> Box<dyn Fn() -> Box<dyn Clock> + Send> {
        let shared = self.shared.clone();
        let clock_slot = self.clock.clone();
        Box::new(move || {
            let epoch = shared.requested.load(Ordering::Acquire);
            let audio = clock_slot.lock().map_or_else(|_| Arc::new(AudioClock::default()), |g| g.clone());
            Box::new(EpochClock { shared: shared.clone(), audio, epoch })
        })
    }

    /// Current audible playhead while playing (`None` when stopped).
    pub fn position(&self) -> Option<Time> {
        let epoch = self.shared.started.load(Ordering::Acquire);
        if epoch == 0 || epoch != self.shared.requested.load(Ordering::Acquire) {
            return None;
        }
        let c = self.clock();
        let rate = self.shared.rate_milli.load(Ordering::Acquire) as f64 / 1000.0;
        let start = Time(self.shared.start_pos.load(Ordering::Acquire));
        Some(start + Time::from_secs_f64(c.now_us() as f64 / 1e6 * rate))
    }

    /// True once the most recent `play` is actually audible: its epoch has
    /// started and the first sample has passed the device's output latency.
    pub fn audible(&self) -> bool {
        let epoch = self.shared.started.load(Ordering::Acquire);
        epoch != 0 && epoch == self.shared.requested.load(Ordering::Acquire) && self.clock().now_us() > 0
    }

    /// Device underruns since start (debug overlay).
    pub fn underruns(&self) -> u64 {
        self.current_clock().underruns()
    }

    /// Latest rendered stereo peak and RMS levels.
    pub fn meters(&self) -> MeterLevels {
        self.shared.meters()
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cl_audio::mixer::MemoryPcm;
    use cl_model::{Clip, Command, MediaAsset, MediaKind, MediaStatus, ProbeInfo, TrackTarget, apply, new_project};

    fn tone_project() -> (Arc<Project>, Arc<MemoryPcm>) {
        let mut p = new_project("a");
        let media = cl_core::MediaId::new();
        let asset = MediaAsset {
            id: media,
            name: "tone.wav".into(),
            path: "/t.wav".into(),
            rel_path: None,
            kind: MediaKind::Audio,
            info: ProbeInfo {
                duration: Time::from_secs(5),
                has_audio: true,
                sample_rate: 48_000,
                channels: 2,
                ..Default::default()
            },
            content_hash: "t".into(),
            status: MediaStatus::Ok,
            proxy: Default::default(),
            bin: None,
            label: None,
            marks: None,
            subclips: Vec::new(),
        };
        apply(&mut p, &Command::ImportMedia { assets: vec![asset.clone()] }).expect("import");
        let clip = Clip::from_media(&asset, Time::ZERO);
        apply(
            &mut p,
            &Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![clip],
                mode: Default::default(),
            },
        )
        .expect("insert");
        let mut pcm = MemoryPcm::default();
        let n = 48_000 * 5;
        pcm.data.insert(media, (0..n * 2).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5).collect());
        (Arc::new(p), Arc::new(pcm))
    }

    #[test]
    fn epoch_clock_tracks_device_time() {
        let (p, pcm) = tone_project();
        let player = AudioPlayer::start(p, pcm, None);
        assert_eq!(player.position(), None);
        let c0 = player.clock();
        player.play(Time::from_secs(1), 1.0);
        let c = player.clock();
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_millis(400));
        let wall = t0.elapsed().as_micros() as i64;
        let audio = c.now_us();
        // Starting the epoch costs at most one drain + device period.
        assert!((wall - audio).abs() < 60_000, "wall {wall} audio {audio}");
        assert_eq!(c0.now_us(), 0, "a clock from an older epoch never advances");
        let pos = player.position().expect("playing");
        assert!(pos > Time::from_millis(1300) && pos < Time::from_millis(1450), "{pos:?}");
        player.stop();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(player.position(), None);
        assert_eq!(c.now_us(), 0);
    }

    #[test]
    fn restart_rebinds_clock() {
        let (p, pcm) = tone_project();
        let player = AudioPlayer::start(p, pcm, None);
        player.play(Time::ZERO, 1.0);
        std::thread::sleep(Duration::from_millis(200));
        player.play(Time::from_secs(3), 1.0);
        let c = player.clock();
        std::thread::sleep(Duration::from_millis(100));
        assert!(c.now_us() < 130_000, "{}", c.now_us());
        let pos = player.position().expect("playing");
        assert!(pos >= Time::from_secs(3) && pos < Time::from_millis(3150), "{pos:?}");
    }

    #[test]
    fn grains_fade_in_and_out() {
        let mut g = vec![1.0f32; 200 * CHANNELS];
        fade_edges(&mut g, 50);
        assert_eq!(g[0], 0.0);
        assert_eq!(g[100 * CHANNELS], 1.0);
        assert!(g[(199) * CHANNELS] < 0.05);
    }
}
