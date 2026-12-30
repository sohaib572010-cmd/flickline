//! Parts of the timeline that were drawn ahead of time, so that heavy places
//! play without dropped frames. A part is shown only while playing, and only
//! as long as nothing in its range changed since.

use crate::packet::FramePacket;
use cl_core::{Time, TimeRange};
use cl_media::proxy::ProxyReader;
use cl_model::{Clip, ClipKind, Project};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct RenderedPart {
    pub range: TimeRange,
    /// [`signature`] of the range when it was drawn.
    pub signature: u64,
    pub frames: Arc<ProxyReader>,
}

#[derive(Debug, Default)]
pub struct RenderedParts {
    /// Every part and whether it still shows what the timeline does.
    parts: Mutex<Vec<(RenderedPart, bool)>>,
}

/// Everything that decides what the pictures in `range` look like.
pub fn signature(p: &Project, range: TimeRange) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let s = &p.settings;
    let json = serde_json::to_string(&(&s.fps, s.canvas.width, s.canvas.height, &s.background));
    let mut text = json.unwrap_or_default();
    for track in p.timeline.tracks.iter().filter(|t| !t.hidden) {
        let reach = |c: &Clip| c.transition_out.as_ref().map_or(Time::ZERO, |t| Time(t.duration.0 / 2 + 1));
        let mut before = Time::ZERO;
        for c in &track.clips {
            // Transitions show a clip before its start and after its end.
            let shown = (c.start - std::mem::replace(&mut before, reach(c)), c.end() + reach(c));
            if shown.0 >= range.end() || shown.1 <= range.start {
                continue;
            }
            let mut c = c.clone();
            c.name.clear();
            c.label = None;
            c.markers.clear();
            c.link = None;
            c.attached_to = None;
            c.grades = None;
            match &mut c.kind {
                ClipKind::Media(m) => m.audio = Default::default(),
                ClipKind::Compound(k) => k.audio = Default::default(),
                _ => {}
            }
            text += &serde_json::to_string(&c).unwrap_or_default();
        }
        text.push('|');
    }
    text.hash(&mut h);
    for (id, a) in &p.media {
        if text.contains(&id.to_string()) {
            (&a.path, &a.content_hash, &a.proxy.motion).hash(&mut h);
            a.proxy.smooth.iter().for_each(|s| s.path.hash(&mut h));
        }
    }
    h.finish()
}

impl RenderedParts {
    pub fn set(&self, parts: Vec<RenderedPart>, p: &Project) {
        if let Ok(mut g) = self.parts.lock() {
            *g = parts.into_iter().map(|part| (part, false)).collect();
        }
        self.check(p);
    }

    pub fn parts(&self) -> Vec<RenderedPart> {
        self.parts.lock().map_or_default(|g| g.iter().map(|(p, _)| p.clone()).collect())
    }

    /// Finds out which parts still hold for `p`.
    pub fn check(&self, p: &Project) {
        let Ok(mut g) = self.parts.lock() else { return };
        for (part, fresh) in g.iter_mut() {
            *fresh = signature(p, part.range) == part.signature;
        }
    }

    /// The stored picture for `t`, if there is one.
    pub fn frame(&self, t: Time) -> Option<(Arc<ProxyReader>, i64)> {
        let g = self.parts.lock().ok()?;
        let (part, _) = g.iter().find(|(p, fresh)| *fresh && p.range.start <= t && t < p.range.end())?;
        Some((part.frames.clone(), (t - part.range.start).to_frame_floor(part.frames.fps())))
    }

    /// [`Self::frame`] as a packet for the window.
    pub fn packet(&self, t: Time, seq: u64, flags: u32) -> Option<FramePacket> {
        let t0 = std::time::Instant::now();
        let (reader, i) = self.frame(t)?;
        let mut p = reader.frame(i).inspect_err(|e| tracing::warn!(%e, "stored picture unreadable")).ok()?;
        let (w, h) = (p.width, p.height);
        let mut data = std::mem::take(&mut p.y);
        data.append(&mut p.u);
        data.append(&mut p.v);
        let us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        Some(FramePacket::new(seq, t.0, flags, w, h, w, w / 2, us, 0, &data))
    }
}
