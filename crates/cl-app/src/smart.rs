//! Analysis-driven edits: split at shot changes, remove silences.
//! Each runs as one transaction (a single undo step).

use crate::app::App;
use crate::{AppError, Result};
use cl_core::{ClipId, Time};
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
            if let Err(e) = self.apply_command(&Command::Split { time: *t, scope: SplitScope::Clips { ids: vec![id] } })
            {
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
                    self.apply_command(&Command::Split { time: *b, scope: SplitScope::Clips { ids: vec![c.id] } })?;
                }
                if *a > c.start + fr {
                    self.apply_command(&Command::Split { time: *a, scope: SplitScope::Clips { ids: vec![c.id] } })?;
                }
                if let Some(mid) = piece_at(*a + fr)? {
                    self.apply_command(&Command::DeleteClips { ids: vec![mid.id], ripple: true })?;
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
}
