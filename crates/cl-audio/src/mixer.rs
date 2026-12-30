//! Timeline audio mixer (§11).
//!
//! Each audible clip is rendered in 2-second output chunks (speed change via
//! WSOLA or resampling, reverse, clip effects). Chunks are processed with a
//! 0.5 s lead-in so stateful DSP (reverb, echo, WSOLA) starts warm, blend into
//! each other and are cached. Gain envelopes, fades, crossfades, pan and
//! loudness normalization are applied per sample afterwards. Clips are summed
//! per track, go through the track's effects, fader and ducking, and are
//! limited on the master.
//!
//! The mix does not depend on how it is cut into blocks: running state is kept
//! per track and warmed up on 0.5 s of audio after a jump.

use crate::dsp::{Limiter, pan_gains};
use crate::fx::{Chain, Ducker};
use crate::stretch::{resample_map, resample_to, wsola};
use crate::{CHANNELS, RATE, db_to_gain, voice};
use cl_core::{ClipId, ClipLinkId, MediaId, Time, TrackId};
use cl_model::{
    AudioProps, ChannelMode, Clip, ClipKind, CompoundClip, FadeCurve, MediaKind, Project, Speed, Timeline, Track,
    TrackKind, Transition,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Supplies decoded PCM (48 kHz interleaved stereo).
pub trait PcmSource: Send + Sync {
    /// Fills `out` with samples of audio stream `stream` of a media file,
    /// starting at source frame `start` (negative or beyond the end yields
    /// silence). Returns `false` when some of the requested audio was not
    /// available (not decoded yet, decode failure); callers must not cache such
    /// output as final.
    fn read(&self, media: MediaId, stream: u32, start: i64, out: &mut [f32]) -> bool;

    /// Hints that source frames from `start` will be read soon. Must not block.
    fn prefetch(&self, _media: MediaId, _stream: u32, _start: i64) {}
}

const CHUNK: i64 = RATE as i64 * 2;
const LEAD: i64 = RATE as i64 / 2;
/// Chunks of processed audio blend into each other over this long.
const BLEND: i64 = 960;
/// Shortest fade at a cut (5 ms), so that no cut clicks.
const DECLICK: i64 = 240;
/// Compounds inside compounds are heard to this depth.
const MAX_DEPTH: u8 = 4;

fn samples(t: Time) -> i64 {
    t.to_samples(RATE)
}

/// Where the sound of a clip comes from.
#[derive(Clone, Copy)]
enum Origin<'a> {
    Media(MediaId, u32),
    Compound(&'a CompoundClip),
}

/// A clip's sound before its envelope.
struct Voice<'a> {
    clip: ClipId,
    origin: Origin<'a>,
    audio: &'a AudioProps,
    source_in: i64,
    /// Output length in samples and as time.
    len: i64,
    duration: Time,
    speed: Cow<'a, Speed>,
    reversed: bool,
}

impl<'a> Voice<'a> {
    /// `None` for clips without sound.
    fn of(p: &'a Project, clip: &'a Clip) -> Option<Self> {
        let (origin, source_in, speed, reversed) = match &clip.kind {
            ClipKind::Media(m) => {
                let asset = p.media.get(&m.media)?;
                if m.freeze.is_some() || !asset.info.has_audio || asset.kind == MediaKind::Image {
                    return None;
                }
                // After relinking, the file can have fewer streams.
                let last = (asset.info.audio_streams.len().max(1) - 1) as u32;
                (Origin::Media(m.media, m.audio_stream.min(last)), m.source_in, Cow::Borrowed(&m.speed), m.reversed)
            }
            ClipKind::Compound(c) => (Origin::Compound(c), c.source_in, Cow::Owned(Speed::constant(c.rate)), false),
            _ => return None,
        };
        let audio = clip.audio()?;
        if !clip.enabled || audio.muted {
            return None;
        }
        Some(Self {
            clip: clip.id,
            origin,
            audio,
            source_in: samples(source_in),
            len: samples(clip.duration),
            duration: clip.duration,
            speed,
            reversed,
        })
    }

    /// Only copied, not processed: any piece fits any other.
    fn plain(&self) -> bool {
        let a = self.audio;
        self.speed.is_identity() && !self.reversed && a.voice_fx.is_none() && a.denoise.is_none() && a.fx.is_empty()
    }

    /// Key of a processed chunk: everything that affects the processed signal.
    fn key(&self, chunk: i64, lo: i64) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.clip, chunk, lo, self.duration, self.source_in, self.reversed).hash(&mut h);
        match self.origin {
            Origin::Media(m, s) => (m, s).hash(&mut h),
            Origin::Compound(c) => serde_json::to_vec(&c.timeline).unwrap_or_default().hash(&mut h),
        }
        let a = self.audio;
        format!("{:?}{:?}{:?}{:?}{:?}", self.speed, a.voice_fx, a.denoise, a.channels, a.fx).hash(&mut h);
        h.finish()
    }

    /// Source frames from `source_in` at output frame `o`, which may lie
    /// outside the clip (crossfades).
    fn source_at(&self, o: i64) -> f64 {
        match &*self.speed {
            Speed::Constant { rate, .. } => o as f64 * rate,
            Speed::Curve { .. } => {
                let at = |o: i64| {
                    self.speed.source_offset(Time::from_samples(o, RATE), self.duration).as_secs_f64() * f64::from(RATE)
                };
                let inside = o.clamp(0, self.len);
                let step = 480.min(self.len).max(1);
                let slope = if o < 0 {
                    (at(step) - at(0)) / step as f64
                } else if o > self.len {
                    (at(self.len) - at(self.len - step)) / step as f64
                } else {
                    0.0
                };
                at(inside) + (o - inside) as f64 * slope
            }
        }
    }
}

/// Crossfade with the neighbour at one end of a clip, in samples from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cross {
    from: i64,
    to: i64,
    curve: FadeCurve,
}

/// How a clip begins or ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Edge {
    /// Goes on without a gap in the neighbour.
    Seamless,
    Cut,
    Cross(Cross),
}

/// Crossfades of linked sound, by the links of the two clips around the cut.
type LinkedFades = HashMap<(ClipLinkId, ClipLinkId), (Time, Time)>;

fn linked_fades(tl: &Timeline) -> LinkedFades {
    let mut out = LinkedFades::new();
    for t in tl.tracks.iter().filter(|t| t.kind == TrackKind::Video) {
        for w in t.clips.windows(2) {
            if let (Some(tr), Some(a), Some(b)) = (&w[0].transition_out, w[0].link, w[1].link)
                && w[0].end() == w[1].start
            {
                out.insert((a, b), tr.window(w[1].start));
            }
        }
    }
    out
}

fn curve_of(tr: &Transition) -> FadeCurve {
    match tr.kind_id.as_str() {
        "audio.linear" => FadeCurve::Linear,
        "audio.exponential" => FadeCurve::Exponential,
        _ => FadeCurve::EqualPower,
    }
}

/// Crossfade window and curve at the cut between two clips of a track.
fn crossing(a: &Clip, b: &Clip, links: &LinkedFades) -> Option<((Time, Time), FadeCurve)> {
    if a.end() != b.start || !a.enabled || !b.enabled {
        return None;
    }
    if let Some(tr) = &a.transition_out {
        return Some((tr.window(b.start), curve_of(tr)));
    }
    links.get(&(a.link?, b.link?)).map(|w| (*w, FadeCurve::EqualPower))
}

/// `b` plays on exactly where `a` stops, as after a split.
fn seamless(a: &Clip, b: &Clip) -> bool {
    if a.end() != b.start || !a.enabled || !b.enabled {
        return false;
    }
    let (Some(x), Some(y)) = (a.audio(), b.audio()) else { return false };
    let level = |p: &AudioProps, t: Time| (p.volume_db.eval(t), p.pan.eval(t));
    let ((v0, p0), (v1, p1)) = (level(x, a.duration), level(y, Time::ZERO));
    let same_sound = x.muted == y.muted
        && x.voice_fx == y.voice_fx
        && x.denoise == y.denoise
        && x.channels == y.channels
        && x.fx == y.fx
        && x.normalize == y.normalize
        && (v0 - v1).abs() < 0.5
        && (p0 - p1).abs() < 0.05;
    let near = |a: Time, b: Time| (samples(a) - samples(b)).abs() <= 1;
    same_sound
        && match (&a.kind, &b.kind) {
            (ClipKind::Media(m), ClipKind::Media(n)) => {
                let used = |m: &cl_model::MediaClip, d: Time| m.speed.source_offset(d, d);
                m.media == n.media
                    && m.audio_stream == n.audio_stream
                    && m.reversed == n.reversed
                    && matches!((&m.speed, &n.speed), (Speed::Constant { .. }, Speed::Constant { .. }))
                    && m.speed == n.speed
                    && if m.reversed {
                        near(n.source_in + used(n, b.duration), m.source_in)
                    } else {
                        near(m.source_in + used(m, a.duration), n.source_in)
                    }
            }
            (ClipKind::Compound(m), ClipKind::Compound(n)) => {
                (m.rate - n.rate).abs() < 1e-9
                    && near(m.source_in + a.duration.scale_f64(m.rate), n.source_in)
                    && m.timeline == n.timeline
            }
            _ => false,
        }
}

/// Running state of a track; `next` is the sample it is ready for.
struct TrackState {
    next: i64,
    chain: Chain,
    duck: Ducker,
    volume: Option<(f32, f32)>,
}

type States = HashMap<(u64, TrackId), TrackState>;

/// Peak and RMS (left, right) of a track after its fader.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TrackLevel {
    pub track: TrackId,
    pub peak: [f32; 2],
    pub rms: [f32; 2],
}

/// Peak and RMS of an interleaved stereo buffer.
pub fn levels(buf: &[f32]) -> ([f32; 2], [f32; 2]) {
    let (mut peak, mut sum) = ([0.0f32; 2], [0.0f32; 2]);
    for f in buf.as_chunks::<2>().0 {
        for c in 0..2 {
            peak[c] = peak[c].max(f[c].abs());
            sum[c] += f[c] * f[c];
        }
    }
    let n = (buf.len() / 2).max(1) as f32;
    (peak, sum.map(|s| (s / n).sqrt()))
}

/// The audio mixer with its processed-chunk cache.
pub struct Mixer {
    cache: Mutex<lru::LruCache<u64, Arc<Vec<f32>>>>,
    limiter: Mutex<Limiter>,
    states: Mutex<States>,
    meters: Mutex<Vec<TrackLevel>>,
    pub limit: bool,
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mixer").field("limit", &self.limit).finish_non_exhaustive()
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(256).unwrap_or(std::num::NonZeroUsize::MIN),
            )),
            limiter: Mutex::new(Limiter::new(-1.0, RATE as f32)),
            states: Mutex::default(),
            meters: Mutex::default(),
            limit: true,
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut c) = self.cache.lock() {
            c.clear();
        }
    }

    /// Levels of the tracks in the block rendered last.
    pub fn track_levels(&self) -> Vec<TrackLevel> {
        self.meters.lock().map_or_default(|m| m.clone())
    }

    /// Mixes `frames` frames starting at timeline sample `start`.
    pub fn render(&self, p: &Project, start: i64, frames: usize, src: &dyn PcmSource) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * CHANNELS];
        if let Ok(mut states) = self.states.lock() {
            let ctx = Mix { mixer: self, p, src };
            ctx.timeline(&p.timeline, start, &mut out, 0, 0, &mut states);
        }
        let master = db_to_gain(p.settings.master_db);
        if (master - 1.0).abs() > 1e-6 {
            for v in &mut out {
                *v *= master;
            }
        }
        if self.limit
            && let Ok(mut lim) = self.limiter.lock()
        {
            for f in out.as_chunks_mut::<2>().0 {
                (f[0], f[1]) = lim.process(f[0], f[1]);
            }
        }
        out
    }

    /// Asks `src` to start decoding the audio needed for timeline samples
    /// `[start, start + frames)` (non-blocking; used ahead of playback).
    pub fn prefetch(&self, p: &Project, start: i64, frames: usize, src: &dyn PcmSource) {
        prefetch(p, &p.timeline, start, frames as i64, src, 0);
    }

    /// Renders an entire clip's processed audio (export / analysis).
    pub fn clip_full(&self, p: &Project, clip: &Clip, src: &dyn PcmSource) -> Vec<f32> {
        let frames = samples(clip.duration).max(0) as usize;
        let mut out = vec![0.0; frames * CHANNELS];
        if let Some(v) = Voice::of(p, clip) {
            Mix { mixer: self, p, src }.segment(&v, 0, 0, 0, &mut out);
        }
        out
    }
}

fn prefetch(p: &Project, tl: &Timeline, start: i64, frames: i64, src: &dyn PcmSource, depth: u8) {
    let end = start + frames;
    let solo = any_solo(tl);
    for clip in tl.tracks.iter().filter(|t| audible(t, solo)).flat_map(|t| &t.clips) {
        let (cs, ce) = (samples(clip.start), samples(clip.end()));
        if ce <= start || cs >= end {
            continue;
        }
        let Some(v) = Voice::of(p, clip) else { continue };
        let local = start.max(cs) - cs;
        match v.origin {
            Origin::Media(m, stream) => {
                let at = if v.reversed { v.source_at(v.len - local) } else { v.source_at(local) };
                src.prefetch(m, stream, v.source_in + at as i64);
            }
            Origin::Compound(c) if depth < MAX_DEPTH => {
                let at = v.source_in + v.source_at(local) as i64;
                prefetch(p, &c.timeline, at, (frames as f64 * c.rate) as i64, src, depth + 1);
            }
            Origin::Compound(_) => {}
        }
    }
}

/// One rendering pass.
struct Mix<'a> {
    mixer: &'a Mixer,
    p: &'a Project,
    src: &'a dyn PcmSource,
}

impl Mix<'_> {
    /// Adds the timeline to `out`. `path` identifies the (nested) timeline in
    /// `states`. Returns `false` when some audio was not available.
    fn timeline(&self, tl: &Timeline, start: i64, out: &mut [f32], path: u64, depth: u8, states: &mut States) -> bool {
        let frames = (out.len() / CHANNELS) as i64;
        let stateful = |t: &Track| !t.audio_fx.is_empty() || t.duck.is_some();
        let cold = |t: &Track| stateful(t) && states.get(&(path, t.id)).is_none_or(|s| s.next != start);
        let jumped = tl.tracks.iter().any(cold);
        if jumped {
            for t in &tl.tracks {
                states.remove(&(path, t.id));
            }
            let lead = LEAD.min(start.max(0));
            if lead > 0 {
                let mut warm = vec![0.0; lead as usize * CHANNELS];
                self.pass(tl, start - lead, &mut warm, path, depth, states);
            }
        }
        debug_assert!(frames >= 0);
        self.pass(tl, start, out, path, depth, states)
    }

    fn pass(&self, tl: &Timeline, start: i64, out: &mut [f32], path: u64, depth: u8, states: &mut States) -> bool {
        let end = start + (out.len() / CHANNELS) as i64;
        let solo = any_solo(tl);
        let links = linked_fades(tl);
        let rate = RATE as f32;
        let mut complete = true;
        let mut meters = Vec::new();
        let mut done: Vec<(&Track, Vec<f32>)> = Vec::new();
        for track in tl.tracks.iter().filter(|t| audible(t, solo)) {
            let mut buf = Vec::new();
            for i in 0..track.clips.len() {
                complete &= self.clip(track, i, &links, start, end, &mut buf, path, depth, states);
            }
            if track.audio_fx.is_empty() && track.duck.is_none() && buf.is_empty() {
                if depth == 0 {
                    meters.push(TrackLevel { track: track.id, peak: [0.0; 2], rms: [0.0; 2] });
                }
                continue;
            }
            buf.resize(out.len(), 0.0);
            let fader = (track.volume_db, track.pan);
            let st = states.entry((path, track.id)).or_insert_with(|| TrackState {
                next: start,
                chain: Chain::new(&track.audio_fx, rate),
                duck: Ducker::default(),
                volume: None,
            });
            if st.next != start {
                st.volume = None;
            }
            st.next = end;
            st.chain.update(&track.audio_fx);
            st.chain.process(&mut buf);
            fade_to(&mut buf, st.volume.replace(fader).unwrap_or(fader), fader);
            done.push((track, buf));
        }
        for i in 0..done.len() {
            if let Some(d) = done[i].0.duck
                && d.source != done[i].0.id
            {
                let mut buf = std::mem::take(&mut done[i].1);
                let key =
                    done.iter().find(|(t, _)| t.id == d.source).map(|(_, b)| b.as_slice()).filter(|b| !b.is_empty());
                if let Some(st) = states.get_mut(&(path, done[i].0.id)) {
                    st.duck.process(&d, key, &mut buf, rate);
                }
                done[i].1 = buf;
            }
        }
        for (track, buf) in &done {
            for (o, v) in out.iter_mut().zip(buf) {
                *o += v;
            }
            if depth == 0 {
                let (peak, rms) = levels(buf);
                meters.push(TrackLevel { track: track.id, peak, rms });
            }
        }
        if depth == 0
            && let Ok(mut m) = self.mixer.meters.lock()
        {
            *m = meters;
        }
        complete
    }

    /// Adds clip `i` of a track to the track's buffer, which stays empty until
    /// there is something to hear.
    #[allow(clippy::too_many_arguments)]
    fn clip(
        &self,
        track: &Track,
        i: usize,
        links: &LinkedFades,
        start: i64,
        end: i64,
        buf: &mut Vec<f32>,
        path: u64,
        depth: u8,
        states: &mut States,
    ) -> bool {
        let clip = &track.clips[i];
        let (cs, ce) = (samples(clip.start), samples(clip.end()));
        let prev = i.checked_sub(1).and_then(|j| track.clips.get(j));
        let next = track.clips.get(i + 1);
        // Handles reach at most as far as the neighbours.
        let reach = |c: Option<&Clip>| c.map_or(0, |c| samples(c.duration));
        if ce + reach(next) <= start || cs - reach(prev) >= end {
            return true;
        }
        let edge = |a: Option<&Clip>, b: Option<&Clip>| -> Edge {
            let (Some(a), Some(b)) = (a, b) else { return Edge::Cut };
            match crossing(a, b, links) {
                Some(((from, to), curve)) if to > from => {
                    Edge::Cross(Cross { from: samples(from) - cs, to: samples(to) - cs, curve })
                }
                _ if seamless(a, b) => Edge::Seamless,
                _ => Edge::Cut,
            }
        };
        let (head, tail) = (edge(prev, Some(clip)), edge(Some(clip), next));
        let len = ce - cs;
        let lo = if let Edge::Cross(c) = head { c.from } else { 0 };
        let hi = if let Edge::Cross(c) = tail { c.to } else { len };
        let (a, b) = (start.max(cs + lo), end.min(cs + hi));
        if a >= b {
            return true;
        }
        let Some(voice) = Voice::of(self.p, clip) else { return true };
        if matches!(voice.origin, Origin::Compound(_)) && depth >= MAX_DEPTH {
            return true;
        }
        let mut seg = vec![0.0; (b - a) as usize * CHANNELS];
        let path = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (path, clip.id).hash(&mut h);
            h.finish()
        };
        let complete = self.segment_at(&voice, a - cs, lo, path, depth, states, &mut seg);
        buf.resize((end - start) as usize * CHANNELS, 0.0);
        let at = (a - start) as usize * CHANNELS;
        let out = &mut buf[at..at + seg.len()];
        envelope(voice.audio, len, head, tail, a - cs, &seg, out);
        complete
    }

    /// Processed audio for local frames from `local` on; `lo` is where the
    /// clip's sound begins (negative with a crossfade before it).
    #[allow(clippy::too_many_arguments)]
    fn segment_at(
        &self,
        v: &Voice<'_>,
        local: i64,
        lo: i64,
        path: u64,
        depth: u8,
        states: &mut States,
        out: &mut [f32],
    ) -> bool {
        if v.plain() {
            let mut whole = true;
            if let Origin::Compound(c) = v.origin {
                // Played straight through, with the running state of its tracks.
                whole = self.timeline(&c.timeline, v.source_in + local, out, path, depth + 1, states);
            } else {
                self.read(v, v.source_in + local, depth, out, &mut whole);
            }
            channels(out, v.audio.channels);
            return whole;
        }
        self.segment(v, local, lo, depth, out)
    }

    /// Like [`Self::segment_at`], through the cache of processed chunks.
    fn segment(&self, v: &Voice<'_>, local: i64, lo: i64, depth: u8, out: &mut [f32]) -> bool {
        let mut complete = true;
        let end = local + (out.len() / CHANNELS) as i64;
        let mut pos = local;
        while pos < end {
            let ci = pos.div_euclid(CHUNK);
            let o0 = ci * CHUNK;
            let to = (o0 + CHUNK).min(end);
            let (chunk, ok) = self.chunk(v, ci, lo, depth);
            complete &= ok;
            let base = o0.max(lo);
            let dst = &mut out[(pos - local) as usize * CHANNELS..(to - local) as usize * CHANNELS];
            let from = (pos - base).max(0) as usize * CHANNELS;
            if let Some(s) = chunk.get(from..) {
                let n = dst.len().min(s.len());
                dst[..n].copy_from_slice(&s[..n]);
            }
            // The previous chunk runs on into this one.
            if o0 > lo && pos < o0 + BLEND {
                let (before, ok) = self.chunk(v, ci - 1, lo, depth);
                complete &= ok;
                let shift = (o0 - (o0 - CHUNK).max(lo)) as usize * CHANNELS;
                for (k, x) in dst.iter_mut().enumerate() {
                    let f = pos + (k / CHANNELS) as i64 - o0;
                    if f >= BLEND {
                        break;
                    }
                    let w = f as f32 / BLEND as f32;
                    let old = before.get(shift + f as usize * CHANNELS + k % CHANNELS).copied().unwrap_or(0.0);
                    *x = old + (*x - old) * w;
                }
            }
            pos = to;
        }
        complete
    }

    fn chunk(&self, v: &Voice<'_>, ci: i64, lo: i64, depth: u8) -> (Arc<Vec<f32>>, bool) {
        let key = v.key(ci, lo);
        if let Some(c) = self.mixer.cache.lock().ok().and_then(|mut c| c.get(&key).cloned()) {
            return (c, true);
        }
        let (buf, complete) = self.render_chunk(v, ci, lo, depth);
        let c = Arc::new(buf);
        // Incomplete chunks (PCM not decoded yet) are used once and re-rendered
        // on the next request instead of caching silence.
        if complete && let Ok(mut cache) = self.mixer.cache.lock() {
            cache.put(key, c.clone());
        }
        (c, complete)
    }

    /// Unprocessed audio of a clip's source.
    fn read(&self, v: &Voice<'_>, start: i64, depth: u8, out: &mut [f32], complete: &mut bool) {
        match v.origin {
            Origin::Media(m, stream) => *complete &= self.src.read(m, stream, start, out),
            Origin::Compound(c) => {
                out.fill(0.0);
                *complete &= self.timeline(&c.timeline, start, out, 0, depth + 1, &mut States::new());
            }
        }
    }

    /// Renders chunk `ci`: output frames `[ci*CHUNK, (ci+1)*CHUNK)` from `lo`
    /// on, computed with a lead-in and followed by the part that blends into
    /// the next chunk.
    fn render_chunk(&self, v: &Voice<'_>, ci: i64, lo: i64, depth: u8) -> (Vec<f32>, bool) {
        let o0 = (ci * CHUNK).max(lo);
        let o1 = (ci + 1) * CHUNK + BLEND;
        if o1 <= o0 {
            return (Vec::new(), true);
        }
        let mut complete = true;
        let lead = LEAD.min(o0 - lo);
        let p0 = o0 - lead; // processing start (output frames)
        let n_out = (o1 - p0) as usize;
        let mut buf = if v.speed.is_identity() && !v.reversed {
            let mut b = vec![0.0f32; n_out * CHANNELS];
            self.read(v, v.source_in + p0, depth, &mut b, &mut complete);
            b
        } else {
            // Source frame range covered by output frames [p0, o1).
            let s0 = v.source_at(p0).floor() as i64;
            let s1 = v.source_at(o1).ceil() as i64 + 2;
            let n_src = (s1 - s0).max(1) as usize;
            let mut raw = vec![0.0f32; n_src * CHANNELS];
            if v.reversed {
                // Output o maps to source total - source_at(o).
                let total = v.source_at(v.len).round() as i64;
                self.read(v, v.source_in + total - s1, depth, &mut raw, &mut complete);
                reverse_frames(&mut raw);
            } else {
                self.read(v, v.source_in + s0, depth, &mut raw, &mut complete);
            }
            match &*v.speed {
                Speed::Constant { preserve_pitch: true, rate } if (*rate - 1.0).abs() > 1e-6 && *rate <= 4.0 => {
                    wsola(&raw, n_out)
                }
                Speed::Constant { .. } => resample_to(&raw, n_out),
                Speed::Curve { .. } => resample_map(&raw, n_out, |j| v.source_at(p0 + j as i64) - s0 as f64),
            }
        };
        channels(&mut buf, v.audio.channels);
        if let Some(fx) = &v.audio.voice_fx {
            voice::apply(&mut buf, fx);
        }
        if let Some(s) = v.audio.denoise {
            crate::denoise::apply(&mut buf, CHANNELS, s);
        }
        crate::fx::apply(&mut buf, &v.audio.fx, RATE as f32);
        buf.drain(..lead as usize * CHANNELS);
        (buf, complete)
    }
}

fn channels(buf: &mut [f32], mode: ChannelMode) {
    if mode == ChannelMode::Stereo {
        return;
    }
    for f in buf.as_chunks_mut::<2>().0 {
        *f = match mode {
            ChannelMode::Stereo => *f,
            ChannelMode::Left => [f[0]; 2],
            ChannelMode::Right => [f[1]; 2],
            ChannelMode::Mono => [f32::midpoint(f[0], f[1]); 2],
            ChannelMode::Swap => [f[1], f[0]],
        };
    }
}

/// Moves a fader (dB, pan) from one setting to another in at most 10 ms.
fn fade_to(buf: &mut [f32], from: (f32, f32), to: (f32, f32)) {
    let gains = |(db, pan): (f32, f32)| {
        let ((l, r), g) = (pan_gains(pan), db_to_gain(db));
        [l * g, r * g]
    };
    let (a, b) = (gains(from), gains(to));
    if a == b && b.iter().all(|g| (g - 1.0).abs() < 1e-6) {
        return;
    }
    let n = (buf.len() / CHANNELS).clamp(1, 512) as f32;
    for (i, f) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let k = ((i as f32 + 1.0) / n).min(1.0);
        f[0] *= a[0] + (b[0] - a[0]) * k;
        f[1] *= a[1] + (b[1] - a[1]) * k;
    }
}

fn reverse_frames(buf: &mut [f32]) {
    let n = buf.len() / CHANNELS;
    for i in 0..n / 2 {
        for ch in 0..CHANNELS {
            buf.swap(i * CHANNELS + ch, (n - 1 - i) * CHANNELS + ch);
        }
    }
}

/// Volume keyframes (per 64-frame block, linearly smoothed), fades, pan and
/// normalization; adds into `out`. `len` is the clip's length, `local` the
/// frame `seg` starts at.
fn envelope(a: &AudioProps, len: i64, head: Edge, tail: Edge, local: i64, seg: &[f32], out: &mut [f32]) {
    const STEP: i64 = 64;
    let (fi, fo) = (samples(a.fade_in), samples(a.fade_out));
    let norm = match (a.normalize, a.measured_lufs) {
        (Some(target), Some(measured)) if measured.is_finite() && measured > -70.0 => {
            db_to_gain((target - measured).clamp(-24.0, 24.0))
        }
        _ => 1.0,
    };
    let declick = DECLICK.min(len / 2).max(1) as f32;
    let at = |frame: i64| {
        let t = Time::from_samples(frame.clamp(0, len), RATE);
        (db_to_gain(a.volume_db.eval(t)), pan_gains(a.pan.eval(t)))
    };
    let frames = (seg.len() / CHANNELS) as i64;
    let mut i = 0;
    while i < frames {
        // Steps lie on a fixed grid of the clip, so any cut into blocks gives
        // the same result.
        let g0 = (local + i).div_euclid(STEP) * STEP;
        let ((v0, p0), (v1, p1)) = (at(g0), at(g0 + STEP));
        let stop = (g0 + STEP - local).min(frames);
        while i < stop {
            let pos = local + i;
            let k = (pos - g0) as f32 / STEP as f32;
            let mut gain = (v0 + (v1 - v0) * k) * norm;
            if fi > 0 && pos < fi {
                gain *= a.fade_in_curve.gain(pos as f32 / fi as f32);
            }
            if fo > 0 && pos > len - fo {
                gain *= a.fade_out_curve.gain((len - pos) as f32 / fo as f32);
            }
            match head {
                Edge::Cross(c) => gain *= c.curve.gain((pos - c.from) as f32 / (c.to - c.from) as f32),
                Edge::Cut => gain *= (pos as f32 / declick).clamp(0.0, 1.0),
                Edge::Seamless => {}
            }
            match tail {
                Edge::Cross(c) => gain *= c.curve.gain((c.to - pos) as f32 / (c.to - c.from) as f32),
                Edge::Cut => gain *= ((len - pos) as f32 / declick).clamp(0.0, 1.0),
                Edge::Seamless => {}
            }
            let j = i as usize * CHANNELS;
            out[j] += seg[j] * gain * (p0.0 + (p1.0 - p0.0) * k);
            out[j + 1] += seg[j + 1] * gain * (p0.1 + (p1.1 - p0.1) * k);
            i += 1;
        }
    }
}

/// Simple in-memory PCM source (tests, small projects).
#[derive(Debug, Default)]
pub struct MemoryPcm {
    pub data: HashMap<MediaId, Vec<f32>>,
}

impl PcmSource for MemoryPcm {
    fn read(&self, media: MediaId, _stream: u32, start: i64, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let Some(d) = self.data.get(&media) else { return true };
        let n = (d.len() / CHANNELS) as i64;
        let frames = (out.len() / CHANNELS) as i64;
        for j in 0..frames {
            let s = start + j;
            if (0..n).contains(&s) {
                out[j as usize * 2] = d[s as usize * 2];
                out[j as usize * 2 + 1] = d[s as usize * 2 + 1];
            }
        }
        true
    }
}

fn any_solo(tl: &Timeline) -> bool {
    tl.tracks.iter().any(|t| t.solo)
}

/// Whether a track is heard. `solo`: some track of the timeline is solo.
fn audible(t: &Track, solo: bool) -> bool {
    !t.muted && (t.solo || !solo) && matches!(t.kind, TrackKind::Audio | TrackKind::Video)
}

/// Clip ids audible at `t` (debug overlay / meters).
pub fn audible_clips(p: &Project, t: Time) -> Vec<ClipId> {
    let solo = any_solo(&p.timeline);
    p.timeline
        .tracks
        .iter()
        .filter(|tr| audible(tr, solo))
        .flat_map(|tr| tr.clips.iter())
        .filter(|c| c.enabled && c.range().contains(t) && c.audio().is_some_and(|a| !a.muted))
        .map(|c| c.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cl_core::KeyframeId;
    use cl_model::*;

    fn project_with_tone(secs: i64) -> (Project, MemoryPcm, ClipId) {
        let mut p = new_project("a");
        let id = MediaId::new();
        let a = MediaAsset {
            id,
            name: "tone".into(),
            path: "/t.wav".into(),
            rel_path: None,
            kind: MediaKind::Audio,
            info: ProbeInfo {
                duration: Time::from_secs(secs),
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
        p.media.insert(id, a.clone());
        let clip = Clip::from_media(&a, Time::ZERO);
        let cid = clip.id;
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
        let n = 48_000 * secs as usize;
        let data: Vec<f32> = (0..n)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.25;
                [v, v]
            })
            .collect();
        let mut pcm = MemoryPcm::default();
        pcm.data.insert(id, data);
        (p, pcm, cid)
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    #[test]
    fn mixes_with_gain_and_fades() {
        let (mut p, pcm, cid) = project_with_tone(4);
        let m = Mixer::new();
        let full = m.render(&p, 0, 48_000, &pcm);
        assert!((rms(&full) - 0.25 / std::f32::consts::SQRT_2).abs() < 0.01, "{}", rms(&full));
        // -6 dB halves amplitude.
        apply(
            &mut p,
            &Command::SetClipProps {
                id: cid,
                patch: serde_json::json!({"kind": {"audio": {"volumeDb": {"base": -6.0206}}}}),
            },
        )
        .expect("vol");
        let half = m.render(&p, 0, 48_000, &pcm);
        assert!((rms(&half) / rms(&full) - 0.5).abs() < 0.01);
        // 1 s fade-in: first sample silent, ramps up.
        apply(
            &mut p,
            &Command::SetClipProps {
                id: cid,
                patch: serde_json::json!({"kind": {"audio": {"fadeIn": Time::from_secs(1).0}}}),
            },
        )
        .expect("fade");
        let f = m.render(&p, 0, 48_000, &pcm);
        assert!(rms(&f[..4800]) < rms(&f[86_400..]) * 0.5);
        // Muted track is silent.
        let tid = p.timeline.tracks.iter().find(|t| t.kind == TrackKind::Audio).map(|t| t.id).expect("track");
        apply(
            &mut p,
            &Command::SetTrackFlags { id: tid, flags: TrackFlags { muted: Some(true), ..Default::default() } },
        )
        .expect("mute");
        assert_eq!(rms(&m.render(&p, 0, 4800, &pcm)), 0.0);
        // So is every other track while one is solo.
        let mut set = |id, flags| apply(&mut p, &Command::SetTrackFlags { id, flags }).expect("flags");
        set(tid, TrackFlags { muted: Some(false), ..Default::default() });
        let main = p.timeline.tracks.iter().find(|t| t.is_main).map(|t| t.id).expect("main");
        let solo = |v| TrackFlags { solo: Some(v), ..Default::default() };
        apply(&mut p, &Command::SetTrackFlags { id: main, flags: solo(true) }).expect("solo");
        assert_eq!(rms(&m.render(&p, 0, 48_000, &pcm)), 0.0);
        apply(&mut p, &Command::SetTrackFlags { id: tid, flags: solo(true) }).expect("solo");
        assert!(rms(&m.render(&p, 0, 48_000, &pcm)) > 0.0);
    }

    #[test]
    fn speed_changes_duration_and_keeps_pitch() {
        let (mut p, pcm, cid) = project_with_tone(4);
        apply(&mut p, &Command::SetSpeed { id: cid, speed: Speed::constant(2.0), unlinked: false }).expect("speed");
        let m = Mixer::new();
        let clip = p.timeline.clip(cid).expect("clip").clone();
        let all = m.clip_full(&p, &clip, &pcm);
        assert_eq!(all.len(), 2 * 48_000 * 2);
        // Zero-crossing frequency stays ~440 Hz with pitch preservation.
        let mono: Vec<f32> = all.chunks(2).map(|c| c[0]).collect();
        let z = mono[4800..43_200].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / 0.8;
        assert!((z - 440.0).abs() < 20.0, "freq {z}");
    }

    #[test]
    fn reverse_reads_backwards() {
        let (mut p, mut pcm, cid) = project_with_tone(2);
        // Ramp signal to check direction.
        let mid = p.timeline.clip(cid).and_then(|c| c.media()).map(|m| m.media).expect("m");
        let ramp: Vec<f32> = (0..96_000).flat_map(|i| [i as f32 / 96_000.0, 0.0]).collect();
        pcm.data.insert(mid, ramp);
        apply(&mut p, &Command::Reverse { ids: vec![cid], unlinked: false }).expect("rev");
        let m = Mixer { limit: false, ..Mixer::new() };
        let out = m.render(&p, 0, 96_000, &pcm);
        // Just after the fade that keeps the cut from clicking.
        assert!(out[2 * 480] > 0.9 && out[2 * 95_000] < 0.05, "{} {}", out[2 * 480], out[2 * 95_000]);
    }

    /// PCM that reports "not decoded yet" until `ready` is set.
    struct LatePcm {
        inner: MemoryPcm,
        ready: std::sync::atomic::AtomicBool,
    }
    impl PcmSource for LatePcm {
        fn read(&self, media: MediaId, stream: u32, start: i64, out: &mut [f32]) -> bool {
            if self.ready.load(std::sync::atomic::Ordering::Relaxed) {
                self.inner.read(media, stream, start, out)
            } else {
                out.fill(0.0);
                false
            }
        }
    }

    #[test]
    fn audio_that_arrives_late_is_not_cached_as_silence() {
        let (p, pcm, _) = project_with_tone(3);
        let late = LatePcm { inner: pcm, ready: false.into() };
        let m = Mixer::new();
        let a = m.render(&p, 0, 4800, &late);
        assert!(a.iter().all(|v| *v == 0.0));
        late.ready.store(true, std::sync::atomic::Ordering::Relaxed);
        let b = m.render(&p, 0, 4800, &late);
        assert!(b.iter().any(|v| v.abs() > 1e-3), "decoded audio is used once available");
    }

    fn set(p: &mut Project, id: ClipId, patch: serde_json::Value) {
        apply(p, &Command::SetClipProps { id, patch }).expect("patch");
    }

    fn unlimited() -> Mixer {
        Mixer { limit: false, ..Mixer::new() }
    }

    /// Largest jump between neighbouring samples beyond what the tone does itself.
    fn worst_step(v: &[f32]) -> f32 {
        v.chunks(2).map(|c| c[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn blocks_do_not_change_the_mix() {
        let (mut p, pcm, cid) = project_with_tone(6);
        set(
            &mut p,
            cid,
            serde_json::json!({"kind": {"audio": {
                "fadeIn": Time::from_secs(1).0,
                "volumeDb": {"base": 0.0, "keyframes": [
                    {"id": KeyframeId::new(), "t": 0, "value": -20.0},
                    {"id": KeyframeId::new(), "t": Time::from_secs(3).0, "value": 0.0},
                ]},
                "fx": [{"enabled": true, "kind": {"type": "compressor", "threshold": -30.0, "ratio": 4.0, "attack": 5.0, "release": 90.0, "makeup": 3.0}}],
            }}}),
        );
        for t in &mut p.timeline.tracks {
            t.audio_fx =
                vec![AudioFx { enabled: true, kind: AudioFxKind::Reverb { size: 0.5, damping: 0.5, mix: 0.3 } }];
        }
        let whole = Mixer::new().render(&p, 0, 240_000, &pcm);
        let m = Mixer::new();
        let mut parts = Vec::new();
        for i in 0..240_000 / 512 {
            parts.extend(m.render(&p, i * 512, 512, &pcm));
        }
        let worst = whole.iter().zip(&parts).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-4, "{worst}");
    }

    #[test]
    fn cuts_do_not_click_and_splits_are_not_heard() {
        let (mut p, pcm, cid) = project_with_tone(4);
        let whole = unlimited().render(&p, 0, 192_000, &pcm);
        apply(&mut p, &Command::Split { time: Time::from_millis(1503), scope: SplitScope::AllTracks, unlinked: false })
            .expect("split");
        let split = unlimited().render(&p, 0, 192_000, &pcm);
        let worst = whole.iter().zip(&split).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-3, "{worst}");
        // Another part of the tone, out of phase, after the cut.
        let track = p.timeline.tracks.iter_mut().find(|t| t.clips.len() == 2).expect("track");
        let ClipKind::Media(m) = &mut track.clips[1].kind else { panic!("media") };
        m.source_in += Time::from_samples(55, RATE);
        let own = worst_step(&whole);
        let cut = unlimited().render(&p, 0, 192_000, &pcm);
        assert!(worst_step(&cut) < own + 0.01, "{} {own}", worst_step(&cut));
        // Processed chunks fit together as well.
        set(
            &mut p,
            cid,
            serde_json::json!({"kind": {"audio": {"fx": [{"enabled": true, "kind": {"type": "pitch", "semitones": 3.0}}]}}}),
        );
        let pitched = unlimited().render(&p, 0, 192_000, &pcm);
        assert!(worst_step(&pitched) < own * 1.35 + 0.01, "{} {own}", worst_step(&pitched));
    }

    #[test]
    fn crossfades_use_the_handles() {
        let (mut p, pcm, _) = project_with_tone(4);
        apply(&mut p, &Command::Split { time: Time::from_secs(2), scope: SplitScope::AllTracks, unlinked: false })
            .expect("split");
        let track = p.timeline.tracks.iter_mut().find(|t| t.clips.len() == 2).expect("track");
        track.clips[0].transition_out = Some(Transition::new("audio.equalPower", Time::from_secs(1)));
        // The same tone on both sides adds up to more than one of them.
        let out = unlimited().render(&p, 0, 192_000, &pcm);
        let level = |s: f64| {
            let i = (s * 48_000.0) as usize * 2;
            rms(&out[i - 960..i + 960])
        };
        assert!((level(2.0) / level(1.0) - std::f32::consts::SQRT_2).abs() < 0.02, "{}", level(2.0) / level(1.0));
        assert!((level(1.4) / level(1.0) - 1.0).abs() < 0.01);
        assert!((level(2.6) / level(1.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn faders_pan_channels_and_ducking() {
        let (mut p, pcm, cid) = project_with_tone(4);
        let tid = p.timeline.locate(cid).map(|(t, _)| p.timeline.tracks[t].id).expect("track");
        let full = rms(&unlimited().render(&p, 48_000, 48_000, &pcm));
        let track = |p: &mut Project, f: &dyn Fn(&mut Track)| {
            f(p.timeline.tracks.iter_mut().find(|t| t.id == tid).expect("track"));
        };
        track(&mut p, &|t| (t.volume_db, t.pan) = (-6.0206, 1.0));
        let m = unlimited();
        let out = m.render(&p, 48_000, 48_000, &pcm);
        assert!(out.chunks(2).all(|f| f[0].abs() < 1e-4));
        let l = m.track_levels().into_iter().find(|l| l.track == tid).expect("meter");
        assert!(l.peak[0] < 1e-4 && l.peak[1] > 0.1);
        track(&mut p, &|t| (t.volume_db, t.pan) = (0.0, 0.0));
        p.settings.master_db = -6.0206;
        assert!((rms(&unlimited().render(&p, 48_000, 48_000, &pcm)) / full - 0.5).abs() < 0.01);
        p.settings.master_db = 0.0;

        // The same sound on a second track turns the first one down.
        let mut copy = p.timeline.tracks.iter().find(|t| t.id == tid).expect("track").clone();
        copy.id = TrackId::new();
        copy.clips[0].id = ClipId::new();
        copy.volume_db = -20.0;
        let source = copy.id;
        p.timeline.tracks.push(copy);
        track(&mut p, &|t| {
            t.duck = Some(Duck { source, amount: 12.0, threshold: -40.0, attack: 20.0, release: 300.0 });
        });
        let _ = m.render(&p, 100_000, 9600, &pcm);
        let l = m.track_levels().into_iter().find(|l| l.track == tid).expect("meter");
        assert!((20.0 * (l.rms[0] / full).log10() + 12.0).abs() < 0.3, "{l:?}");
    }

    /// Phase 7 target: 16 tracks with EQ and compressor in a quarter of a core.
    #[test]
    #[ignore = "timing; run in release"]
    fn sixteen_tracks_are_cheap() {
        let (mut p, pcm, cid) = project_with_tone(10);
        let t = p.timeline.locate(cid).map(|(t, _)| p.timeline.tracks[t].clone()).expect("track");
        for i in 0..15 {
            let mut t = t.clone();
            t.id = TrackId::new();
            t.clips[0].id = ClipId::new();
            t.volume_db = -i as f32;
            p.timeline.tracks.push(t);
        }
        let band = |frequency| EqBand { frequency, gain: 3.0, q: 1.0 };
        for t in &mut p.timeline.tracks {
            t.audio_fx = vec![
                AudioFx {
                    enabled: true,
                    kind: AudioFxKind::Eq {
                        low_cut: 80.0,
                        bands: [band(100.0), band(500.0), band(2000.0), band(8000.0)],
                        high_cut: 14_000.0,
                    },
                },
                AudioFx {
                    enabled: true,
                    kind: AudioFxKind::Compressor {
                        threshold: -20.0,
                        ratio: 3.0,
                        attack: 5.0,
                        release: 80.0,
                        makeup: 2.0,
                    },
                },
            ];
        }
        let m = Mixer::new();
        let t0 = std::time::Instant::now();
        for i in 0..937 {
            let _ = m.render(&p, i * 512, 512, &pcm);
        }
        let share = t0.elapsed().as_secs_f64() / 10.0;
        println!("16 tracks: {:.1} % of a core", share * 100.0);
        assert!(share < 0.25, "{share}");
    }
}
