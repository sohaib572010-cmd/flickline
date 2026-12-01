//! Playback engine thread (§12): seek coalescing, paused exact frames,
//! render-ahead during playback with late-frame dropping, loop/range, J/K/L
//! rates, and statistics for the debug overlay.

use crate::clock::{Clock, Monotonic};
use crate::packet::{FLAG_FLUSH, FLAG_PAUSED, FLAG_SCRUB};
use crate::services::Services;
use crate::transport::FrameSlot;
use cl_core::{Rational, Time, TimeRange};
use cl_model::Project;
use cl_render::{FrameRequest, Quality, RenderOptions};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How far ahead playback starts decoders for clips that are about to begin.
const PREFETCH_AHEAD: Duration = Duration::from_millis(600);

/// After the last scrub seek, wait this long and then re-render the exact
/// frame (scrub frames may show the nearest already-decoded source frame).
const SCRUB_SETTLE: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlaybackState {
    Stopped,
    Playing { rate: f32 },
    Scrubbing,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStats {
    pub rendered: u64,
    pub dropped: u64,
    pub seeks: u64,
    pub coalesced_seeks: u64,
    pub last_render_ms: f32,
    pub avg_render_ms: f32,
    /// Current playhead (flicks).
    pub position: i64,
    /// Max |frame pts - clock| at production time (µs) since play started.
    pub max_lead_us: i64,
    pub min_lead_us: i64,
}

enum Msg {
    Project(Arc<Project>),
    Seek { t: Time, scrub: bool },
    Play { rate: f32 },
    Pause,
    Configure { width: u32, height: u32, quality: Quality },
    Loop(Option<TimeRange>),
    Shutdown,
}

/// Handle to the playback thread.
pub struct Playback {
    tx: Sender<Msg>,
    stats: Arc<Mutex<PlaybackStats>>,
    pub slot: FrameSlot,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playback").finish_non_exhaustive()
    }
}

struct Worker {
    services: Arc<Services>,
    project: Arc<Project>,
    slot: FrameSlot,
    stats: Arc<Mutex<PlaybackStats>>,
    clock: Box<dyn Fn() -> Box<dyn Clock>>,
    width: u32,
    height: u32,
    quality: Quality,
    position: Time,
    state: PlaybackState,
    loop_range: Option<TimeRange>,
    seq: u64,
    dirty: bool,
    lookahead: i64,
    /// Upcoming-clip decode requests for the prefetch thread.
    prefetch_tx: Option<Sender<FrameRequest>>,
    /// Clips already prefetched in this play pass.
    prefetched: std::collections::HashSet<cl_core::ClipId>,
    /// The current play pass: its clock, start position and next frame index.
    /// It survives messages that do not move the playhead (preview resize,
    /// project edits), so the frame schedule stays locked to the audio clock.
    /// Seek, play and pause end it.
    pass: Option<PlayPass>,
}

/// One continuous run of playback against one audio epoch.
struct PlayPass {
    clock: Box<dyn Clock>,
    start: Time,
    k: i64,
}

impl Worker {
    fn fps(&self) -> Rational {
        self.project.settings.fps
    }

    /// Starts decoders for video clips that become visible within
    /// `PREFETCH_AHEAD` of `t`, primed at the clip's first visible frame, so
    /// crossing into a new clip never blocks on an ffmpeg spawn + GOP decode
    /// (a source of dropped frames / stutter at cuts).
    fn prefetch_upcoming(&mut self, t: Time) {
        let Some(tx) = &self.prefetch_tx else { return };
        let ahead = t + Time::from_secs_f64(PREFETCH_AHEAD.as_secs_f64());
        if ahead >= self.project.duration() {
            return;
        }
        let opts = RenderOptions { width: self.width, height: self.height, quality: self.quality };
        let media = self.services.media.as_ref();
        let now: std::collections::HashSet<_> =
            cl_render::renderer::video_requests(&cl_model::eval::evaluate(&self.project, t), media, opts)
                .into_iter()
                .map(|(c, _)| c)
                .collect();
        let future = cl_render::renderer::video_requests(&cl_model::eval::evaluate(&self.project, ahead), media, opts);
        for (clip, req) in future {
            if now.contains(&clip) || !self.prefetched.insert(clip) {
                continue;
            }
            // Re-evaluate at the clip's start so the decoder begins exactly
            // where playback will first need it.
            let start = self
                .project
                .timeline
                .tracks
                .iter()
                .flat_map(|tr| tr.clips.iter())
                .find(|c| c.id == clip)
                .map(|c| c.start)
                .filter(|s| *s > t);
            let req = start
                .and_then(|s| {
                    cl_render::renderer::video_requests(&cl_model::eval::evaluate(&self.project, s), media, opts)
                        .into_iter()
                        .find(|(c, _)| *c == clip)
                        .map(|(_, r)| r)
                })
                .unwrap_or(req);
            let _ = tx.try_send(req);
        }
    }

    fn publish(&mut self, t: Time, flags: u32) -> bool {
        self.seq += 1;
        // Scrub frames keep the preview's resolution (rendering them at half
        // size made scrubbing look pixelated and, by changing the decode size
        // bucket, restarted decoders on every scrub start/stop). Responsiveness
        // comes from the media pool's scrub mode instead.
        let scrub = (flags & FLAG_SCRUB) != 0;
        self.services.media.set_scrubbing(scrub);
        let res = self.services.render_packet(&self.project, t, self.width, self.height, self.quality, self.seq, flags);
        if scrub {
            self.services.media.set_scrubbing(false);
        }
        match res {
            Ok(p) => {
                let ms =
                    p.bytes.get(40..44).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes) as f32 / 1000.0;
                self.slot.push(p);
                if let Ok(mut s) = self.stats.lock() {
                    s.rendered += 1;
                    s.last_render_ms = ms;
                    s.avg_render_ms = if s.rendered == 1 { ms } else { s.avg_render_ms * 0.95 + ms * 0.05 };
                    s.position = t.0;
                }
                true
            }
            Err(e) => {
                tracing::warn!(%e, "preview render failed");
                false
            }
        }
    }

    fn handle(&mut self, m: Msg) -> bool {
        match m {
            Msg::Project(p) => {
                self.services.sync_project(&p);
                self.project = p;
                self.dirty = true;
            }
            Msg::Seek { t, scrub } => {
                self.position = t.max(Time::ZERO);
                self.dirty = true;
                self.pass = None;
                if !matches!(self.state, PlaybackState::Playing { .. }) {
                    // A plain seek (e.g. pointer release) ends scrubbing so the
                    // frame is rendered at full quality again.
                    self.state = if scrub { PlaybackState::Scrubbing } else { PlaybackState::Stopped };
                }
                if let Ok(mut s) = self.stats.lock() {
                    s.seeks += 1;
                }
            }
            Msg::Play { rate } => {
                self.state = PlaybackState::Playing { rate };
                self.pass = None;
            }
            Msg::Pause => {
                self.state = PlaybackState::Stopped;
                self.dirty = true;
                self.pass = None;
            }
            Msg::Configure { width, height, quality } => {
                self.width = width.max(16);
                self.height = height.max(16);
                self.quality = quality;
                self.dirty = true;
            }
            Msg::Loop(r) => self.loop_range = r,
            Msg::Shutdown => return false,
        }
        true
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            // Paused / scrubbing: render the latest requested frame only.
            if !matches!(self.state, PlaybackState::Playing { .. }) {
                let m = if self.state == PlaybackState::Scrubbing {
                    match rx.recv_timeout(SCRUB_SETTLE) {
                        Ok(m) => Some(m),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                } else {
                    match rx.recv() {
                        Ok(m) => Some(m),
                        Err(_) => return,
                    }
                };
                let Some(m) = m else {
                    // Scrubbing went idle: show the exact frame at full quality.
                    self.state = PlaybackState::Stopped;
                    let t = self.position.floor_to_frame(self.fps());
                    self.publish(t, FLAG_PAUSED);
                    continue;
                };
                if !self.handle(m) {
                    return;
                }
                let mut coalesced = 0;
                while let Ok(m) = rx.try_recv() {
                    coalesced += 1;
                    if !self.handle(m) {
                        return;
                    }
                }
                if coalesced > 0
                    && let Ok(mut s) = self.stats.lock()
                {
                    s.coalesced_seeks += coalesced;
                }
                if self.dirty && !matches!(self.state, PlaybackState::Playing { .. }) {
                    self.dirty = false;
                    let t = self.position.floor_to_frame(self.fps());
                    let flags = if self.state == PlaybackState::Scrubbing { FLAG_SCRUB } else { FLAG_PAUSED };
                    self.publish(t, flags);
                }
                continue;
            }
            // Playing.
            let PlaybackState::Playing { rate } = self.state else { continue };
            self.dirty = false;
            let fps = self.fps();
            let fd = Time::frame_duration(fps);
            if self.pass.is_none() {
                // A new pass: the clock binds to the audio epoch of the most
                // recent `play`, and frame k is shown at clock time k * fd.
                self.pass = Some(PlayPass { clock: (self.clock)(), start: self.position, k: 0 });
                if let Ok(mut s) = self.stats.lock() {
                    s.max_lead_us = i64::MIN;
                    s.min_lead_us = i64::MAX;
                }
                self.prefetched.clear();
            }
            let end = self.loop_range.map_or_else(|| self.project.duration(), |r| r.end());
            'play: loop {
                while let Ok(m) = rx.try_recv() {
                    if !self.handle(m) {
                        return;
                    }
                    // Only a playhead move (seek/play/pause) ends the pass;
                    // resizes and edits just change what the next frame shows.
                    if self.pass.is_none() || !matches!(self.state, PlaybackState::Playing { .. }) {
                        break 'play;
                    }
                }
                let Some(pass) = self.pass.as_mut() else { break 'play };
                let now_us = pass.clock.now_us();
                let speed = f64::from(rate.abs().max(0.01));
                let dir = if rate < 0.0 { -1 } else { 1 };
                let fd_us = fd.as_secs_f64() * 1e6 / speed;
                // Never schedule behind the clock: skip straight to the frame
                // that is due now instead of dropping late frames one by one.
                let due_k = (now_us as f64 / fd_us).floor() as i64;
                let mut frame_flags = 0;
                if self.dirty {
                    // A live edit (filter/effect/animation/transform) arrived while playing:
                    // discard pre-edit lookahead frames and immediately re-render the current
                    // frame so the change takes effect without waiting for lookahead to drain.
                    self.dirty = false;
                    self.slot.clear();
                    pass.k = due_k.max(0);
                    frame_flags = FLAG_FLUSH;
                } else if pass.k < due_k {
                    if let Ok(mut s) = self.stats.lock() {
                        s.dropped += (due_k - pass.k) as u64;
                    }
                    pass.k = due_k;
                }
                let k = pass.k;
                let frame_t = pass.start + Time(fd.0 * k * dir);
                let frame_us = (k as f64 * fd_us) as i64;
                if frame_t >= end || frame_t < Time::ZERO {
                    self.pass = None;
                    if let Some(r) = self.loop_range {
                        self.position = r.start;
                        self.dirty = false;
                        break 'play;
                    }
                    self.state = PlaybackState::Stopped;
                    self.position = end.min(frame_t.max(Time::ZERO));
                    break 'play;
                }
                // Too far ahead of the clock: wait on the message channel (not a blind sleep)
                // so edits, seeks, or pause wake the worker immediately with zero delay.
                let lead_us = frame_us - now_us;
                let max_lead = (self.lookahead as f64 * fd_us) as i64;
                if frame_flags == 0 && lead_us > max_lead {
                    let wait = Duration::from_micros((lead_us - max_lead).clamp(200, 10_000) as u64);
                    match rx.recv_timeout(wait) {
                        Ok(m) => {
                            if !self.handle(m) {
                                return;
                            }
                            if self.pass.is_none() || !matches!(self.state, PlaybackState::Playing { .. }) {
                                break 'play;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    continue;
                }
                if let Ok(mut s) = self.stats.lock() {
                    s.max_lead_us = s.max_lead_us.max(lead_us);
                    s.min_lead_us = s.min_lead_us.min(lead_us);
                }
                pass.k += 1;
                self.publish(frame_t, frame_flags);
                self.position = frame_t;
                if dir > 0 && k % 3 == 0 {
                    self.prefetch_upcoming(frame_t);
                }
            }
        }
    }
}

impl Playback {
    /// Starts the playback thread. `clock` builds the clock used when play starts.
    pub fn start(
        services: Arc<Services>,
        project: Arc<Project>,
        clock: Option<Box<dyn Fn() -> Box<dyn Clock> + Send>>,
    ) -> Self {
        let (tx, rx) = unbounded();
        let slot = FrameSlot::new();
        let stats = Arc::new(Mutex::new(PlaybackStats::default()));
        services.sync_project(&project);
        let clock: Box<dyn Fn() -> Box<dyn Clock> + Send> =
            clock.unwrap_or_else(|| Box::new(|| Box::new(Monotonic::new())));
        let w_slot = slot.clone();
        let w_stats = stats.clone();
        // Prefetch thread: primes decoders for upcoming clips off the render path.
        let (pf_tx, pf_rx) = crossbeam_channel::bounded::<FrameRequest>(16);
        let pf_media = services.media.clone();
        let prefetch_tx = std::thread::Builder::new()
            .name("prefetch".into())
            .spawn(move || {
                while let Ok(req) = pf_rx.recv() {
                    pf_media.prefetch(&req);
                }
            })
            .ok()
            .map(|_| pf_tx);
        let handle = std::thread::Builder::new()
            .name("playback".into())
            .spawn(move || {
                let worker = Worker {
                    services,
                    project,
                    slot: w_slot,
                    stats: w_stats,
                    clock: Box::new(move || clock()),
                    width: 960,
                    height: 540,
                    quality: Quality::Full,
                    position: Time::ZERO,
                    state: PlaybackState::Stopped,
                    loop_range: None,
                    seq: 0,
                    dirty: true,
                    lookahead: 4,
                    prefetch_tx,
                    prefetched: std::collections::HashSet::new(),
                    pass: None,
                };
                worker.run(rx);
            })
            .ok();
        Self { tx, stats, slot, handle }
    }

    pub fn set_project(&self, p: Arc<Project>) {
        let _ = self.tx.send(Msg::Project(p));
    }
    pub fn seek(&self, t: Time, scrub: bool) {
        let _ = self.tx.send(Msg::Seek { t, scrub });
    }
    pub fn play(&self, rate: f32) {
        let _ = self.tx.send(Msg::Play { rate });
    }
    pub fn pause(&self) {
        let _ = self.tx.send(Msg::Pause);
    }
    pub fn configure(&self, width: u32, height: u32, quality: Quality) {
        let _ = self.tx.send(Msg::Configure { width, height, quality });
    }
    pub fn set_loop(&self, r: Option<TimeRange>) {
        let _ = self.tx.send(Msg::Loop(r));
    }
    pub fn stats(&self) -> PlaybackStats {
        self.stats.lock().map_or_default(|s| s.clone())
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        self.slot.close();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
