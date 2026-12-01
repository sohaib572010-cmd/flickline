//! Timeline audio mixer (§11).
//!
//! Each audible clip is rendered in 2-second output chunks (speed change via
//! WSOLA or resampling, reverse, voice FX). Chunks are processed with a
//! 0.5 s lead-in so stateful DSP (reverb, echo, WSOLA) starts warm, and are
//! cached. Gain envelopes, fades, pan and loudness normalization are applied
//! per sample afterwards, then clips are summed per track and limited.

use crate::dsp::{Limiter, equal_power, pan_gains};
use crate::stretch::{resample_map, resample_to, wsola};
use crate::{CHANNELS, RATE, db_to_gain, voice};
use cl_core::{ClipId, MediaId, Time};
use cl_model::{Clip, ClipKind, MediaKind, Project, Speed, Timeline, TrackKind};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Supplies decoded PCM (48 kHz interleaved stereo).
pub trait PcmSource: Send + Sync {
    /// Fills `out` with media samples starting at source frame `start`
    /// (negative or beyond the end yields silence). Returns `false` when some
    /// of the requested audio was not available (not decoded yet, decode
    /// failure); callers must not cache such output as final.
    fn read(&self, media: MediaId, start: i64, out: &mut [f32]) -> bool;

    /// Hints that source frames from `start` will be read soon. Must not block.
    fn prefetch(&self, _media: MediaId, _start: i64) {}
}

const CHUNK: i64 = RATE as i64 * 2;
const LEAD: i64 = RATE as i64 / 2;

fn samples(t: Time) -> i64 {
    t.to_samples(RATE)
}

/// Key of a processed chunk: everything that affects the processed signal.
fn chunk_key(clip: &Clip, chunk: i64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    clip.id.hash(&mut h);
    chunk.hash(&mut h);
    clip.duration.hash(&mut h);
    if let ClipKind::Media(m) = &clip.kind {
        m.media.hash(&mut h);
        m.source_in.hash(&mut h);
        m.reversed.hash(&mut h);
        format!("{:?}{:?}{:?}", m.speed, m.audio.voice_fx, m.audio.denoise).hash(&mut h);
    }
    h.finish()
}

/// The audio mixer with its processed-chunk cache.
pub struct Mixer {
    cache: Mutex<lru::LruCache<u64, Arc<Vec<f32>>>>,
    limiter: Mutex<Limiter>,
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
            limit: true,
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut c) = self.cache.lock() {
            c.clear();
        }
    }

    /// Mixes `frames` frames starting at timeline sample `start`.
    pub fn render(&self, p: &Project, start: i64, frames: usize, src: &dyn PcmSource) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * CHANNELS];
        self.mix_timeline(p, &p.timeline, start, frames, src, &mut out, 0);
        if self.limit
            && let Ok(mut lim) = self.limiter.lock()
        {
            for f in out.as_chunks_mut::<2>().0 {
                let (l, r) = lim.process(f[0], f[1]);
                f[0] = l;
                f[1] = r;
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn mix_timeline(
        &self,
        p: &Project,
        tl: &Timeline,
        start: i64,
        frames: usize,
        src: &dyn PcmSource,
        out: &mut [f32],
        depth: u8,
    ) {
        let end = start + frames as i64;
        let any_solo = false;
        for track in &tl.tracks {
            if track.muted || !(track.kind == TrackKind::Audio || track.kind == TrackKind::Video) || any_solo {
                continue;
            }
            for clip in &track.clips {
                let cs = samples(clip.start);
                let ce = samples(clip.end());
                if ce <= start || cs >= end || !clip.enabled {
                    continue;
                }
                let a = start.max(cs);
                let b = end.min(ce);
                let len = (b - a) as usize;
                let local = a - cs;
                let seg = match &clip.kind {
                    ClipKind::Media(m) => {
                        if m.audio.muted || m.freeze.is_some() {
                            continue;
                        }
                        let Some(asset) = p.media.get(&m.media) else { continue };
                        if !asset.info.has_audio || asset.kind == MediaKind::Image {
                            continue;
                        }
                        self.clip_segment(clip, local, len, src)
                    }
                    ClipKind::Compound(cc) if depth < 4 => {
                        let mut buf = vec![0.0f32; len * CHANNELS];
                        let inner = samples(cc.source_in) + local;
                        self.mix_timeline(p, &cc.timeline, inner, len, src, &mut buf, depth + 1);
                        buf
                    }
                    _ => continue,
                };
                let Some(props) = clip.audio() else { continue };
                apply_envelope(
                    clip,
                    props,
                    local,
                    &seg,
                    &mut out[(a - start) as usize * CHANNELS..(b - start) as usize * CHANNELS],
                );
            }
        }
    }

    /// Processed (speed/reverse/voice) clip audio for local frames `[local, local+len)`.
    fn clip_segment(&self, clip: &Clip, local: i64, len: usize, src: &dyn PcmSource) -> Vec<f32> {
        let mut out = Vec::with_capacity(len * CHANNELS);
        let mut pos = local;
        let end = local + len as i64;
        while pos < end {
            let ci = pos / CHUNK;
            let chunk = self.chunk(clip, ci, src);
            let off = (pos - ci * CHUNK) as usize;
            let take = ((ci + 1) * CHUNK).min(end) - pos;
            let s = off * CHANNELS;
            let e = (s + take as usize * CHANNELS).min(chunk.len());
            out.extend_from_slice(&chunk[s.min(e)..e]);
            let missing = take as usize * CHANNELS - (e - s.min(e));
            out.extend(std::iter::repeat_n(0.0, missing));
            pos += take;
        }
        out
    }

    fn chunk(&self, clip: &Clip, ci: i64, src: &dyn PcmSource) -> Arc<Vec<f32>> {
        let key = chunk_key(clip, ci);
        if let Some(c) = self.cache.lock().ok().and_then(|mut c| c.get(&key).cloned()) {
            return c;
        }
        let (buf, complete) = render_chunk(clip, ci, src);
        let c = Arc::new(buf);
        // Incomplete chunks (PCM not decoded yet) are used once and re-rendered
        // on the next request instead of caching silence.
        if complete && let Ok(mut cache) = self.cache.lock() {
            cache.put(key, c.clone());
        }
        c
    }

    /// Asks `src` to start decoding the audio needed for timeline samples
    /// `[start, start + frames)` (non-blocking; used ahead of playback).
    pub fn prefetch(&self, p: &Project, start: i64, frames: usize, src: &dyn PcmSource) {
        let end = start + frames as i64;
        for track in &p.timeline.tracks {
            if track.muted || !(track.kind == TrackKind::Audio || track.kind == TrackKind::Video) {
                continue;
            }
            for clip in &track.clips {
                let ClipKind::Media(m) = &clip.kind else { continue };
                let cs = samples(clip.start);
                let ce = samples(clip.end());
                if ce <= start || cs >= end || !clip.enabled || m.audio.muted {
                    continue;
                }
                let local = (start.max(cs) - cs) as f64;
                let rate = m.speed.mean_rate();
                let src_at = samples(m.source_in) + (local * rate) as i64;
                src.prefetch(m.media, src_at);
            }
        }
    }

    /// Renders an entire clip's processed audio (export / analysis).
    pub fn clip_full(&self, clip: &Clip, src: &dyn PcmSource) -> Vec<f32> {
        let frames = samples(clip.duration).max(0) as usize;
        self.clip_segment(clip, 0, frames, src)
    }
}

/// Renders chunk `ci` of a media clip: output frames `[ci*CHUNK, (ci+1)*CHUNK)`
/// clipped to the clip duration, computed with a lead-in.
fn render_chunk(clip: &Clip, ci: i64, src: &dyn PcmSource) -> (Vec<f32>, bool) {
    let ClipKind::Media(m) = &clip.kind else { return (Vec::new(), true) };
    let dur = samples(clip.duration);
    let o0 = ci * CHUNK;
    let o1 = ((ci + 1) * CHUNK).min(dur);
    if o1 <= o0 {
        return (Vec::new(), true);
    }
    let complete;
    let lead = LEAD.min(o0);
    let p0 = o0 - lead; // processing start (output frames)
    let n_out = (o1 - p0) as usize;
    let src_in = samples(m.source_in);
    let rate = m.speed.mean_rate();
    let identity = m.speed.is_identity() && !m.reversed;
    let mut buf = if identity {
        let mut b = vec![0.0f32; n_out * CHANNELS];
        complete = src.read(m.media, src_in + p0, &mut b);
        b
    } else {
        // Source frame range covered by output frames [p0, o1).
        let total_src = (dur as f64 * rate).round() as i64;
        let src_at = |o: i64| -> f64 {
            match &m.speed {
                Speed::Constant { rate, .. } => o as f64 * rate,
                Speed::Curve { .. } => {
                    let off = m.speed.source_offset(Time::from_samples(o, RATE), clip.duration);
                    off.to_samples(RATE) as f64
                }
            }
        };
        let s0 = src_at(p0).floor() as i64;
        let s1 = src_at(o1).ceil() as i64 + 2;
        let n_src = (s1 - s0).max(1) as usize;
        let mut raw = vec![0.0f32; n_src * CHANNELS];
        if m.reversed {
            // Output o maps to source total_src - src_at(o).
            let rs0 = src_in + total_src - s1;
            complete = src.read(m.media, rs0, &mut raw);
            reverse_frames(&mut raw);
        } else {
            complete = src.read(m.media, src_in + s0, &mut raw);
        }
        match &m.speed {
            Speed::Constant { preserve_pitch: true, rate } if (*rate - 1.0).abs() > 1e-6 && *rate <= 4.0 => {
                wsola(&raw, n_out)
            }
            Speed::Constant { .. } => resample_to(&raw, n_out),
            Speed::Curve { .. } => resample_map(&raw, n_out, |j| src_at(p0 + j as i64) - s0 as f64),
        }
    };
    if let Some(fx) = &m.audio.voice_fx {
        voice::apply(&mut buf, fx);
    }
    if let Some(s) = m.audio.denoise {
        crate::denoise::apply(&mut buf, CHANNELS, s);
    }
    buf.drain(..lead as usize * CHANNELS);
    (buf, complete)
}

fn reverse_frames(buf: &mut [f32]) {
    let n = buf.len() / CHANNELS;
    for i in 0..n / 2 {
        for ch in 0..CHANNELS {
            buf.swap(i * CHANNELS + ch, (n - 1 - i) * CHANNELS + ch);
        }
    }
}

/// Volume keyframes (per 64-frame block, linearly smoothed), equal-power
/// fades, pan and normalization; adds into `out`.
fn apply_envelope(clip: &Clip, a: &cl_model::AudioProps, local: i64, seg: &[f32], out: &mut [f32]) {
    let dur = samples(clip.duration).max(1);
    let fi = samples(a.fade_in);
    let fo = samples(a.fade_out);
    let norm = match (a.normalize, a.measured_lufs) {
        (Some(target), Some(measured)) if measured.is_finite() && measured > -70.0 => {
            db_to_gain((target - measured).clamp(-24.0, 24.0))
        }
        _ => 1.0,
    };
    let frames = seg.len() / CHANNELS;
    let mut prev_g = db_to_gain(a.volume_db.eval(Time::from_samples(local, RATE)));
    let mut i = 0;
    while i < frames {
        let block = 64.min(frames - i);
        let t = Time::from_samples(local + (i + block) as i64, RATE);
        let g = db_to_gain(a.volume_db.eval(t));
        let pan = a.pan.eval(t);
        let (pl, pr) = pan_gains(pan);
        for k in 0..block {
            let j = i + k;
            let pos = local + j as i64;
            let mut gain = prev_g + (g - prev_g) * (k as f32 / block as f32);
            if fi > 0 && pos < fi {
                gain *= equal_power(pos as f32 / fi as f32);
            }
            if fo > 0 && pos > dur - fo {
                gain *= equal_power((dur - pos) as f32 / fo as f32);
            }
            gain *= norm;
            out[j * 2] += seg[j * 2] * gain * pl;
            out[j * 2 + 1] += seg[j * 2 + 1] * gain * pr;
        }
        prev_g = g;
        i += block;
    }
}

/// Simple in-memory PCM source (tests, small projects).
#[derive(Debug, Default)]
pub struct MemoryPcm {
    pub data: HashMap<MediaId, Vec<f32>>,
}

impl PcmSource for MemoryPcm {
    fn read(&self, media: MediaId, start: i64, out: &mut [f32]) -> bool {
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

/// Clip ids audible at `t` (debug overlay / meters).
pub fn audible_clips(p: &Project, t: Time) -> Vec<ClipId> {
    p.timeline
        .tracks
        .iter()
        .filter(|tr| !tr.muted)
        .flat_map(|tr| tr.clips.iter())
        .filter(|c| c.enabled && c.range().contains(t) && c.audio().is_some_and(|a| !a.muted))
        .map(|c| c.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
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
        };
        p.media.insert(id, a.clone());
        let clip = Clip::from_media(&a, Time::ZERO);
        let cid = clip.id;
        apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![clip] })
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
    }

    #[test]
    fn speed_changes_duration_and_keeps_pitch() {
        let (mut p, pcm, cid) = project_with_tone(4);
        apply(&mut p, &Command::SetSpeed { id: cid, speed: Speed::constant(2.0) }).expect("speed");
        let m = Mixer::new();
        let clip = p.timeline.clip(cid).expect("clip").clone();
        let all = m.clip_full(&clip, &pcm);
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
        apply(&mut p, &Command::Reverse { ids: vec![cid] }).expect("rev");
        let m = Mixer { limit: false, ..Mixer::new() };
        let out = m.render(&p, 0, 96_000, &pcm);
        assert!(out[0] > 0.9 && out[2 * 95_000] < 0.05, "{} {}", out[0], out[2 * 95_000]);
    }

    /// PCM that reports "not decoded yet" until `ready` is set.
    struct LatePcm {
        inner: MemoryPcm,
        ready: std::sync::atomic::AtomicBool,
    }
    impl PcmSource for LatePcm {
        fn read(&self, media: MediaId, start: i64, out: &mut [f32]) -> bool {
            if self.ready.load(std::sync::atomic::Ordering::Relaxed) {
                self.inner.read(media, start, out)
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
}
