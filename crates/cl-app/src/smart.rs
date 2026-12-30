//! Analysis-driven edits: split at shot changes, remove silences.
//! Each runs as one transaction (a single undo step).

use crate::app::App;
use crate::{AppError, Result};
use cl_core::{ClipId, Time, TrackId};
use cl_model::{ApplyResult, Clip, Command, SplitScope};
use std::path::Path;

/// Source ↔ timeline mapping of a plain (constant speed, forward) media clip.
struct Mapping {
    start: Time,
    end: Time,
    source_in: Time,
    rate: f64,
}

impl Mapping {
    fn of(c: &Clip) -> Result<Self> {
        let m = c.media().ok_or_else(|| AppError::Internal("select a video or audio clip".into()))?;
        if m.reversed || m.freeze.is_some() || !matches!(m.speed, cl_model::Speed::Constant { .. }) {
            return Err(AppError::Internal("not available for reversed, frozen or speed-curve clips".into()));
        }
        Ok(Self { start: c.start, end: c.end(), source_in: m.source_in, rate: m.speed.mean_rate().max(1e-6) })
    }
    fn source_len(&self) -> Time {
        (self.end - self.start).scale_f64(self.rate)
    }
    fn to_timeline(&self, s: Time) -> Time {
        self.start + (s - self.source_in).scale_f64(1.0 / self.rate)
    }
}

impl App {
    fn clip_and_path(&self, id: ClipId) -> Result<(Clip, String, Mapping)> {
        let p = self.snapshot()?;
        let c = p.timeline.clips().find(|c| c.id == id).cloned().ok_or_else(|| AppError::NotFound(id.to_string()))?;
        let map = Mapping::of(&c)?;
        let media = c.media().map(|m| m.media).ok_or_else(|| AppError::Internal("not a media clip".into()))?;
        let path = p.media.get(&media).map(|a| a.path.clone()).ok_or_else(|| AppError::NotFound(media.to_string()))?;
        Ok((c, path, map))
    }

    /// Splits a clip at every shot change (`sensitivity` 0..1). Returns the
    /// number of cuts made.
    pub fn split_at_scenes(&self, id: ClipId, sensitivity: f32) -> Result<(usize, Option<ApplyResult>)> {
        let (_, path, map) = self.clip_and_path(id)?;
        let cuts =
            cl_media::analysis::scene_changes(Path::new(&path), map.source_in, Some(map.source_len()), sensitivity)?;
        let min = Time::from_millis(300);
        let mut times: Vec<Time> = cuts
            .into_iter()
            .map(|s| map.to_timeline(s))
            .filter(|t| *t > map.start + min && *t < map.end - min)
            .collect();
        times.dedup_by(|a, b| *a - *b < min);
        if times.is_empty() {
            return Ok((0, None));
        }
        self.begin_transaction("Split at scene changes")?;
        // Latest first: the left part keeps the original id.
        for t in times.iter().rev() {
            if let Err(e) = self.apply_command(&Command::Split {
                time: *t,
                scope: SplitScope::Clips { ids: vec![id] },
                unlinked: false,
            }) {
                let _ = self.rollback_transaction();
                return Err(e);
            }
        }
        Ok((times.len(), Some(self.commit_transaction()?)))
    }

    /// Cuts silent stretches out of a clip with ripple delete. `padding`
    /// keeps a little room around speech. Returns the time removed.
    pub fn remove_silences(
        &self,
        id: ClipId,
        noise_db: f32,
        min_secs: f32,
        padding: f32,
    ) -> Result<(Time, Option<ApplyResult>)> {
        let (_, path, map) = self.clip_and_path(id)?;
        let quiet =
            cl_media::analysis::silences(Path::new(&path), map.source_in, Some(map.source_len()), noise_db, min_secs)?;
        let pad = Time::from_secs_f64(f64::from(padding.max(0.0)));
        let fr = Time::from_millis(40);
        let ranges: Vec<(Time, Time)> = quiet
            .into_iter()
            .map(|(a, b)| (map.to_timeline(a) + pad, map.to_timeline(b) - pad))
            .map(|(a, b)| (a.max(map.start), b.min(map.end)))
            .filter(|(a, b)| *b - *a > fr)
            .collect();
        if ranges.is_empty() {
            return Ok((Time::ZERO, None));
        }
        // Split pieces stay on the clip's track: find them by position there.
        let track = self
            .snapshot()?
            .timeline
            .tracks
            .iter()
            .find(|t| t.clips.iter().any(|c| c.id == id))
            .map(|t| t.id)
            .ok_or_else(|| AppError::NotFound(id.to_string()))?;
        let piece_at = |t: Time| -> Result<Option<Clip>> {
            let p = self.snapshot()?;
            Ok(p.timeline
                .tracks
                .iter()
                .find(|tr| tr.id == track)
                .and_then(|tr| tr.clips.iter().find(|c| c.start <= t && t < c.end()).cloned()))
        };
        self.begin_transaction("Remove silences")?;
        let mut removed = Time::ZERO;
        // Latest first, so earlier ranges keep their timeline positions.
        for (a, b) in ranges.iter().rev() {
            let step = || -> Result<()> {
                let Some(c) = piece_at(*a)? else { return Ok(()) };
                if *b < c.end() - fr {
                    self.apply_command(&Command::Split {
                        time: *b,
                        scope: SplitScope::Clips { ids: vec![c.id] },
                        unlinked: false,
                    })?;
                }
                if *a > c.start + fr {
                    self.apply_command(&Command::Split {
                        time: *a,
                        scope: SplitScope::Clips { ids: vec![c.id] },
                        unlinked: false,
                    })?;
                }
                if let Some(mid) = piece_at(*a + fr)? {
                    self.apply_command(&Command::DeleteClips { ids: vec![mid.id], ripple: true, unlinked: false })?;
                }
                Ok(())
            };
            if let Err(e) = step() {
                let _ = self.rollback_transaction();
                return Err(e);
            }
            removed += *b - *a;
        }
        Ok((removed, Some(self.commit_transaction()?)))
    }

    /// Turns the ducking of a track into volume keyframes on its clips and
    /// switches the ducking off. Returns the number of clips changed.
    pub fn duck_to_keyframes(&self, track: TrackId) -> Result<(usize, Option<ApplyResult>)> {
        const BLOCK: usize = cl_audio::RATE as usize / 100;
        let mut p = cl_model::Project::clone(&*self.snapshot()?);
        let find = |p: &cl_model::Project| {
            p.timeline.track(track).cloned().ok_or_else(|| AppError::NotFound(track.to_string()))
        };
        let own = find(&p)?;
        let duck = own.duck.ok_or_else(|| AppError::Internal("this track has no ducking".into()))?;
        let end = own.clips.iter().map(Clip::end).max().unwrap_or(Time::ZERO);
        // Only the track that is listened to, as loud as the mixer hears it.
        p.timeline.tracks.retain(|t| t.id == duck.source);
        p.settings.master_db = 0.0;
        for t in &mut p.timeline.tracks {
            t.duck = None;
        }
        let pool = cl_media::PcmPool::new(16);
        pool.sync_assets(p.media.values());
        let mut mixer = cl_audio::mixer::Mixer::new();
        mixer.limit = false;
        let rate = cl_audio::RATE as f32;
        let total = end.to_samples(cl_audio::RATE).max(0) as usize;
        let mut ducker = cl_audio::fx::Ducker::default();
        // Gain in dB every 10 ms.
        let mut gains: Vec<f32> = vec![0.0];
        let mut at = 0;
        while at < total {
            let n = (BLOCK * 100).min(total - at);
            let key = mixer.render(&p, at as i64, n, &pool);
            let mut one = vec![1.0f32; n * 2];
            ducker.process(&duck, Some(&key), &mut one, rate);
            gains.extend(one.chunks(BLOCK * 2).filter_map(|c| c.last()).map(|g| 20.0 * g.max(1e-6).log10()));
            at += n;
        }
        let time = |i: usize| Time::from_samples((i * BLOCK) as i64, cl_audio::RATE);
        let mut commands = Vec::new();
        for c in &own.clips {
            let Some(audio) = c.audio() else { continue };
            let inside: Vec<(Time, f32)> = gains
                .iter()
                .enumerate()
                .map(|(i, g)| (time(i) - c.start, *g))
                .filter(|(t, _)| *t >= Time::ZERO && *t <= c.duration)
                .collect();
            if inside.iter().all(|(_, g)| *g > -0.1) {
                continue;
            }
            let mut keep = simplify(&inside, 0.25);
            // Its own volume curve stays exact where it bends.
            keep.extend(audio.volume_db.keyframes.iter().map(|k| {
                let i = inside.partition_point(|(t, _)| *t < k.t).min(inside.len() - 1);
                (k.t, inside[i].1)
            }));
            keep.sort_by_key(|(t, _)| *t);
            keep.dedup_by_key(|(t, _)| *t);
            let mut volume = cl_model::Animatable::constant(audio.volume_db.base);
            for (t, g) in keep {
                volume.set_keyframe(t, (audio.volume_db.eval(t) + g).max(-60.0), cl_model::Interp::Linear);
            }
            let patch = serde_json::json!({ "kind": { "audio": { "volumeDb": volume } } });
            commands.push(Command::SetClipProps { id: c.id, patch });
        }
        let changed = commands.len();
        commands.push(Command::SetTrackAudio {
            id: track,
            audio: cl_model::command::TrackAudio {
                volume_db: own.volume_db,
                pan: own.pan,
                fx: own.audio_fx,
                duck: None,
            },
        });
        let r = self.apply_command(&Command::Batch { label: "Ducking to keyframes".into(), commands })?;
        Ok((changed, Some(r)))
    }
}

/// The points of a curve that are needed to stay within `eps` of it.
fn simplify(points: &[(Time, f32)], eps: f32) -> Vec<(Time, f32)> {
    let Some(last) = points.len().checked_sub(1) else { return Vec::new() };
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[last] = true;
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let ((ta, va), (tb, vb)) = (points[a], points[b]);
        let span = (tb - ta).0.max(1) as f32;
        let off = |i: usize| (points[i].1 - (va + (vb - va) * (points[i].0 - ta).0 as f32 / span)).abs();
        if let Some(far) = (a + 1..b).max_by(|x, y| off(*x).total_cmp(&off(*y)))
            && off(far) > eps
        {
            keep[far] = true;
            open.extend([(a, far), (far, b)]);
        }
    }
    points.iter().zip(keep).filter_map(|(p, k)| k.then_some(*p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplified_curves_keep_their_corners() {
        let p: Vec<_> = (0..100).map(|i| (Time(i), if i < 40 { 0.0 } else { -12.0 })).collect();
        let s = simplify(&p, 0.1);
        assert_eq!(s, [(Time(0), 0.0), (Time(39), 0.0), (Time(40), -12.0), (Time(99), -12.0)]);
        assert_eq!(simplify(&[], 0.1), [] as [(cl_core::Time, f32); 0]);
    }
}
