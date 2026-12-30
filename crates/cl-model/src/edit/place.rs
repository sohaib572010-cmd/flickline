//! Putting clips on the timeline, moving them and taking them away.

use super::compound::replace_media;
use super::sync::{Ctx, expand_groups, locate_member, members, ripple};
use super::trim::{across, split_at, split_clip, trim_end_raw, trim_start_raw};
use super::{
    expand_ids, frame, free_track, insert_track, is_main_magnet, locate, main_idx, main_reorder_insert, natural_kind,
    not_found, place_or_relocate, settle, tidy_text,
};
use crate::command::{PasteLane, PlaceMode, TrackTarget};
use crate::error::EditError;
use crate::project::Project;
use crate::timeline::{Clip, ClipGroup, ClipKind, TrackKind};
use cl_core::{ClipId, ClipLinkId, GroupId, Time, TimeRange, TrackId};
use std::collections::{HashMap, HashSet};

/// Clips for one track, at the times they should get.
struct Lane {
    /// `None`: any free track.
    dest: Option<TrackId>,
    clips: Vec<Clip>,
}

pub(super) fn span(clips: &[Clip]) -> TimeRange {
    let start = clips.iter().map(|c| c.start).min().unwrap_or(Time::ZERO);
    TimeRange::from_bounds(start, clips.iter().map(Clip::end).max().unwrap_or(start))
}

/// Clears `range` on a track: clips in it are cut back or removed.
fn carve(p: &mut Project, ti: usize, range: TimeRange, except: &[ClipId], cx: &mut Ctx) {
    let fr = frame(p);
    let mut out = Vec::new();
    for mut c in std::mem::take(&mut p.timeline.tracks[ti].clips) {
        if except.contains(&c.id) || !c.range().intersects(&range) {
            out.push(c);
            continue;
        }
        // Its partners stay as they are, so they no longer belong together.
        c.link = None;
        let left = range.start - c.start >= fr;
        let right = c.end() - range.end() >= fr;
        if left && right {
            let (mut a, mut b) = split_clip(&c, range.start);
            a.transition_out = None;
            trim_start_raw(&mut b, range.end());
            out.extend([a, b]);
        } else if left {
            trim_end_raw(&mut c, range.start);
            c.transition_out = None;
            out.push(c);
        } else if right {
            let by = range.end() - c.start;
            trim_start_raw(&mut c, range.end());
            cx.head_moved(c.id, by);
            out.push(c);
        }
    }
    p.timeline.tracks[ti].clips = out;
}

/// Splits what lies across `at` on `tracks` and opens a gap of `by` there.
fn open_gap(p: &mut Project, tracks: &[usize], at: Time, by: Time, cx: &mut Ctx) -> Result<(), EditError> {
    let ids: Vec<ClipId> = tracks
        .iter()
        .flat_map(|ti| p.timeline.tracks[*ti].clips.iter().filter(|c| c.start < at && at < c.end()).map(|c| c.id))
        .collect();
    let cut = across(p, at, &ids, false)?;
    split_at(p, at, &cut, cx)?;
    ripple(p, tracks, at, by, &[]);
    Ok(())
}

fn place_lanes(p: &mut Project, mut lanes: Vec<Lane>, mode: PlaceMode, cx: &mut Ctx) -> Result<(), EditError> {
    lanes.retain(|l| !l.clips.is_empty());
    for l in &mut lanes {
        l.clips.sort_by_key(|c| c.start);
    }
    let index = |p: &Project, l: &Lane| l.dest.and_then(|id| p.timeline.track_index(id));
    // The main track first: the others follow where it puts things.
    lanes.sort_by_key(|l| !index(p, l).is_some_and(|i| p.timeline.tracks[i].is_main));
    let all = lanes.iter().map(|l| span(&l.clips)).reduce(|a, b| a.union(&b)).unwrap_or_default();
    let on_magnet = lanes.first().and_then(|l| index(p, l)).filter(|i| is_main_magnet(p, *i));
    if mode == PlaceMode::Insert {
        let mut dests: Vec<usize> = lanes.iter().filter_map(|l| index(p, l)).collect();
        if p.settings.edit.ripple_all {
            dests = (0..p.timeline.tracks.len()).collect();
        }
        dests.retain(|i| !p.timeline.tracks[*i].locked);
        let mut at = all.start.snap_to_frame(p.settings.fps);
        if let Some(i) = on_magnet {
            at = at.min(p.timeline.tracks[i].end());
        }
        open_gap(p, &dests, at, all.duration, cx)?;
        for c in lanes.iter_mut().flat_map(|l| &mut l.clips) {
            c.start += at - all.start;
        }
    }
    let mut shift = Time::ZERO;
    let mut link_shift: HashMap<ClipLinkId, Time> = HashMap::new();
    for l in lanes {
        let Lane { dest, mut clips } = l;
        for c in &mut clips {
            let by = c.link.and_then(|l| link_shift.get(&l)).copied().unwrap_or(shift);
            c.start = (c.start + by).max(Time::ZERO);
        }
        let ti = dest.and_then(|id| p.timeline.track_index(id));
        let kind = natural_kind(p, &clips[0]);
        let Some(ti) = ti.filter(|i| !p.timeline.tracks[*i].locked && p.timeline.tracks[*i].kind == kind) else {
            let ti = free_track(p, kind, span(&clips), ti, &[]);
            place_or_relocate(p, ti, clips);
            continue;
        };
        if is_main_magnet(p, ti) && mode == PlaceMode::Auto {
            let wanted: Vec<(ClipId, Option<ClipLinkId>, Time)> =
                clips.iter().map(|c| (c.id, c.link, c.start)).collect();
            main_reorder_insert(&mut p.timeline.tracks[ti], clips);
            for (i, (id, link, want)) in wanted.into_iter().enumerate() {
                let by = p.timeline.clip(id).map_or(want, |c| c.start) - want;
                if i == 0 {
                    shift = by;
                }
                if let Some(l) = link {
                    link_shift.insert(l, by);
                }
            }
            continue;
        }
        if matches!(mode, PlaceMode::Overwrite | PlaceMode::Replace) {
            let ids: Vec<ClipId> = clips.iter().map(|c| c.id).collect();
            for c in &clips {
                carve(p, ti, c.range(), &ids, cx);
            }
        }
        place_or_relocate(p, ti, clips);
    }
    Ok(())
}

/// Checks and normalizes clips that come from outside.
fn check_new(p: &Project, clips: &mut [Clip]) -> Result<(), EditError> {
    let fr = frame(p);
    let mut seen = HashSet::new();
    for c in clips {
        if p.timeline.clip(c.id).is_some() || !seen.insert(c.id) {
            return Err(EditError::Invalid(format!("clip id {} already exists", c.id)));
        }
        if let Some(m) = c.media()
            && !p.media.contains_key(&m.media)
        {
            return Err(not_found("media", m.media));
        }
        if c.duration < fr {
            return Err(EditError::Invalid("clip too short".into()));
        }
        c.attached_to = None;
        let was = c.kind.clone();
        tidy_text(&was, &mut c.kind, &serde_json::Value::Null);
    }
    Ok(())
}

pub(super) fn insert_clips(
    p: &mut Project,
    at: Time,
    target: TrackTarget,
    mut clips: Vec<Clip>,
    mode: PlaceMode,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    if clips.is_empty() {
        return Err(EditError::NoOp);
    }
    check_new(p, &mut clips)?;
    let kind = natural_kind(p, &clips[0]);
    if clips.iter().any(|c| natural_kind(p, c) != kind) {
        return Err(EditError::Invalid("inserted clips must share a track kind".into()));
    }
    let main = main_idx(p)?;
    let dest = match target {
        TrackTarget::Main if kind != TrackKind::Video => {
            return Err(EditError::Invalid("only video and images can go on the main track".into()));
        }
        TrackTarget::Main => Some(main),
        TrackTarget::Auto => {
            (kind == TrackKind::Video && p.timeline.tracks[main].clips.is_empty() && !p.timeline.tracks[main].locked)
                .then_some(main)
        }
        TrackTarget::Existing { id } => Some(p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?),
        TrackTarget::NewAbove { id } | TrackTarget::NewBelow { id } => {
            let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
            Some(insert_track(p, kind, if matches!(target, TrackTarget::NewAbove { .. }) { ti } else { ti + 1 }))
        }
    };
    if dest.is_some_and(|i| p.timeline.tracks[i].locked) {
        return Err(EditError::Locked);
    }
    if target == TrackTarget::Auto {
        cx.auto.extend(clips.iter().map(|c| c.id));
    }
    let mut t = at.max(Time::ZERO);
    if mode == PlaceMode::Replace
        && let Some(ti) = dest
        && let Some(ci) = p.timeline.tracks[ti].clip_at(t)
    {
        let old = &p.timeline.tracks[ti].clips[ci];
        if let (1, Some(m), Some(_)) = (clips.len(), clips[0].media(), old.media()) {
            return replace_media(p, old.id, m.media);
        }
        t = old.start;
    }
    for c in &mut clips {
        c.start = t;
        t += c.duration;
    }
    let dest = dest.map(|i| p.timeline.tracks[i].id);
    place_lanes(p, vec![Lane { dest, clips }], mode, cx)
}

/// Which track each clip goes to when the first one changes track: the others
/// of its kind keep their distance to it. Missing tracks are made.
fn shifted_lanes(p: &mut Project, from: TrackId, to: TrackId, lanes: &mut [Lane]) {
    let kind = p.timeline.track(from).map(|t| t.kind);
    if from == to || kind != p.timeline.track(to).map(|t| t.kind) {
        return;
    }
    let row: Vec<TrackId> = p.timeline.tracks.iter().filter(|t| Some(t.kind) == kind).map(|t| t.id).collect();
    let pos = |id: TrackId| row.iter().position(|t| *t == id);
    let (Some(a), Some(b)) = (pos(from), pos(to)) else { return };
    let mut above: Vec<TrackId> = Vec::new();
    let mut below: Vec<TrackId> = Vec::new();
    for l in lanes {
        let Some(i) = l.dest.and_then(pos) else { continue };
        let j = (i + b).cast_signed() - a.cast_signed();
        let kind = kind.unwrap_or(TrackKind::Video);
        l.dest = if j < 0 {
            while above.len() < j.unsigned_abs() {
                let first = above.last().copied().unwrap_or(row[0]);
                let at = p.timeline.track_index(first).unwrap_or(0);
                let at = insert_track(p, kind, at);
                above.push(p.timeline.tracks[at].id);
            }
            Some(above[j.unsigned_abs() - 1])
        } else if let Some(id) = row.get(j.unsigned_abs()) {
            Some(*id)
        } else if kind == TrackKind::Audio {
            let n = j.unsigned_abs() - row.len() + 1;
            while below.len() < n {
                let at = insert_track(p, kind, usize::MAX);
                below.push(p.timeline.tracks[at].id);
            }
            Some(below[n - 1])
        } else {
            // Nothing goes under the main track.
            None
        };
    }
}

pub(super) fn move_clips(
    p: &mut Project,
    asked: &[ClipId],
    delta: Time,
    target: Option<TrackTarget>,
    mode: PlaceMode,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let ids = if unlinked { expand_groups(p, asked) } else { expand_ids(p, asked) };
    let primary = *ids.first().ok_or(EditError::NoOp)?;
    let mut first = Time::MAX;
    for id in &ids {
        let asked = if asked.contains(id) { *id } else { primary };
        let (ti, ci) = locate_member(p, *id, asked)?;
        first = first.min(p.timeline.tracks[ti].clips[ci].start);
    }
    // The clips move as one: none may start before zero.
    let mut delta = delta.max(-first);
    if delta == Time::ZERO && target.is_none() {
        return Err(EditError::NoOp);
    }
    let (pti, pci) = locate(p, primary)?;
    let from = p.timeline.tracks[pti].id;
    let kind = natural_kind(p, &p.timeline.tracks[pti].clips[pci]);
    let to = match target {
        None | Some(TrackTarget::Auto) => from,
        Some(TrackTarget::Main) => p.timeline.tracks[main_idx(p)?].id,
        Some(TrackTarget::Existing { id }) => {
            if p.timeline.track(id).ok_or_else(|| not_found("track", id))?.locked {
                return Err(EditError::Locked);
            }
            id
        }
        Some(t @ (TrackTarget::NewAbove { id } | TrackTarget::NewBelow { id })) => {
            let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
            let at = insert_track(p, kind, if matches!(t, TrackTarget::NewAbove { .. }) { ti } else { ti + 1 });
            p.timeline.tracks[at].id
        }
    };
    let mut lanes: Vec<Lane> = Vec::new();
    let mut taken = Time::ZERO;
    let goal = p.timeline.tracks[pti].clips.get(pci).map_or(Time::ZERO, |c| c.start) + delta;
    for ti in 0..p.timeline.tracks.len() {
        let magnet = is_main_magnet(p, ti);
        let t = &mut p.timeline.tracks[ti];
        let clips: Vec<Clip> = t.clips.extract_if(.., |c| ids.contains(&c.id)).collect();
        if clips.is_empty() {
            continue;
        }
        if magnet {
            taken = clips.iter().filter(|c| c.end() <= goal).map(|c| c.duration).fold(Time::ZERO, |a, d| a + d);
        }
        lanes.push(Lane { dest: Some(t.id), clips });
    }
    shifted_lanes(p, from, to, &mut lanes);
    if mode != PlaceMode::Auto
        && lanes.iter().any(|l| main_idx(p).is_ok_and(|m| l.dest == Some(p.timeline.tracks[m].id)))
    {
        // Close the gap the clips leave, so that they land on what was under
        // the pointer.
        settle(p, cx)?;
        cx.rebase(p);
        delta = (delta - taken).max(-first);
    }
    for c in lanes.iter_mut().flat_map(|l| &mut l.clips) {
        c.start += delta;
    }
    if unlinked {
        cx.loose.extend(&ids);
    }
    if target == Some(TrackTarget::Auto) {
        cx.auto.extend(&ids);
    }
    place_lanes(p, lanes, mode, cx)
}

pub(super) fn paste_clips(
    p: &mut Project,
    at: Time,
    lanes: &[PasteLane],
    groups: &[Vec<ClipId>],
    mode: PlaceMode,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let main = main_idx(p)?;
    let at = at.max(Time::ZERO);
    let mut links: HashMap<ClipLinkId, ClipLinkId> = HashMap::new();
    let mut ids = HashSet::new();
    let mut out = Vec::new();
    for l in lanes.iter().filter(|l| !l.clips.is_empty()) {
        let mut clips = l.clips.clone();
        check_new(p, &mut clips)?;
        for c in &mut clips {
            if !ids.insert(c.id) {
                return Err(EditError::Invalid(format!("clip id {} already exists", c.id)));
            }
            c.start = at + c.start.max(Time::ZERO);
            c.link = c.link.map(|l| *links.entry(l).or_default());
        }
        let kind = natural_kind(p, &clips[0]);
        if clips.iter().any(|c| natural_kind(p, c) != kind) {
            return Err(EditError::Invalid("clips of a lane must share a track kind".into()));
        }
        clips.sort_by_key(|c| c.start);
        if clips.windows(2).any(|w| w[0].end() > w[1].start) {
            return Err(EditError::Invalid("the pasted clips overlap".into()));
        }
        let known = l.track.and_then(|id| p.timeline.track(id)).filter(|t| t.kind == kind && !t.locked).map(|t| t.id);
        let dest = known.or_else(|| {
            let t = &p.timeline.tracks[main];
            (kind == TrackKind::Video && t.clips.is_empty() && !t.locked && out.is_empty()).then_some(t.id)
        });
        if dest.is_none() {
            cx.auto.extend(clips.iter().map(|c| c.id));
        }
        out.push(Lane { dest, clips });
    }
    if out.is_empty() {
        return Err(EditError::NoOp);
    }
    for g in groups {
        let clips: Vec<ClipId> = g.iter().copied().filter(|id| ids.contains(id)).collect();
        if clips.len() > 1 {
            p.timeline.groups.push(ClipGroup { id: GroupId::new(), clips });
        }
    }
    place_lanes(p, out, mode, cx)
}

/// Moves clips left over the time that `removed` ranges of their track took.
fn close_up(p: &mut Project, removed: &[(usize, TimeRange)]) {
    for ti in 0..p.timeline.tracks.len() {
        let all = p.settings.edit.ripple_all;
        let mut gone: Vec<TimeRange> = removed.iter().filter(|(i, _)| all || *i == ti).map(|(_, r)| *r).collect();
        if gone.is_empty() || p.timeline.tracks[ti].locked || is_main_magnet(p, ti) {
            continue;
        }
        gone.sort_by_key(|r| r.start);
        let mut merged: Vec<TimeRange> = Vec::new();
        for r in gone {
            match merged.last_mut().filter(|m| m.end() >= r.start) {
                Some(m) => *m = m.union(&r),
                None => merged.push(r),
            }
        }
        for c in &mut p.timeline.tracks[ti].clips {
            let by = merged.iter().filter(|r| r.end() <= c.start).fold(Time::ZERO, |a, r| a + r.duration);
            c.start -= by;
        }
    }
}

pub(super) fn delete_clips(
    p: &mut Project,
    asked: &[ClipId],
    is_ripple: bool,
    unlinked: bool,
) -> Result<(), EditError> {
    let ids = if unlinked { expand_groups(p, asked) } else { expand_ids(p, asked) };
    let first = *ids.first().ok_or(EditError::NoOp)?;
    let mut removed: Vec<(usize, TimeRange)> = Vec::new();
    for id in &ids {
        let (ti, ci) = locate_member(p, *id, if asked.contains(id) { *id } else { first })?;
        let c = p.timeline.tracks[ti].clips.remove(ci);
        if is_ripple || (p.settings.edit.ripple_all && is_main_magnet(p, ti)) {
            removed.push((ti, c.range()));
        }
    }
    close_up(p, &removed);
    Ok(())
}

/// Removes everything between two times on unlocked tracks.
pub(super) fn delete_range(
    p: &mut Project,
    start: Time,
    end: Time,
    is_ripple: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let (start, end) = (start.max(Time::ZERO).snap_to_frame(p.settings.fps), end.snap_to_frame(p.settings.fps));
    if end <= start {
        return Err(EditError::NoOp);
    }
    let open: Vec<usize> = (0..p.timeline.tracks.len()).filter(|i| !p.timeline.tracks[*i].locked).collect();
    for at in [start, end] {
        open_gap(p, &open, at, Time::ZERO, cx)?;
    }
    for ti in &open {
        for c in p.timeline.tracks[*ti].clips.iter().filter(|c| c.start >= start && c.end() <= end) {
            for m in members(p, c.id, false) {
                locate_member(p, m, c.id)?;
            }
        }
    }
    let (mut later, mut removed) = (false, false);
    for ti in &open {
        let t = &mut p.timeline.tracks[*ti];
        let was = t.clips.len();
        t.clips.retain(|c| c.end() <= start || c.start >= end);
        removed |= t.clips.len() != was;
        later |= t.clips.iter().any(|c| c.start >= end);
    }
    if is_ripple && later {
        ripple(p, &open, end, start - end, &[]);
    } else if !removed {
        return Err(EditError::NoOp);
    }
    Ok(())
}

pub(super) fn insert_time(p: &mut Project, at: Time, duration: Time, cx: &mut Ctx) -> Result<(), EditError> {
    let at = at.max(Time::ZERO).snap_to_frame(p.settings.fps);
    let duration = duration.snap_to_frame(p.settings.fps);
    let open: Vec<usize> = (0..p.timeline.tracks.len()).filter(|i| !p.timeline.tracks[*i].locked).collect();
    if duration <= Time::ZERO || !open.iter().any(|i| p.timeline.tracks[*i].end() > at) {
        return Err(EditError::NoOp);
    }
    if open.iter().any(|i| is_main_magnet(p, *i) && p.timeline.tracks[*i].end() > at) {
        return Err(EditError::Invalid("turn off the main track magnet to leave a gap".into()));
    }
    open_gap(p, &open, at, duration, cx)
}

/// Closes the gap at `at` on a track, or all of them.
pub(super) fn close_gaps(p: &mut Project, track: TrackId, at: Option<Time>) -> Result<(), EditError> {
    let ti = p.timeline.track_index(track).ok_or_else(|| not_found("track", track))?;
    if p.timeline.tracks[ti].locked {
        return Err(EditError::Locked);
    }
    let mut gaps = Vec::new();
    let mut t = Time::ZERO;
    for c in &p.timeline.tracks[ti].clips {
        if c.start > t && at.is_none_or(|at| t <= at && at < c.start) {
            gaps.push((ti, TimeRange::from_bounds(t, c.start)));
        }
        t = c.end();
    }
    if gaps.is_empty() {
        return Err(EditError::NoOp);
    }
    close_up(p, &gaps);
    if is_main_magnet(p, ti) {
        for (_, r) in gaps.iter().rev() {
            super::shift_after(&mut p.timeline.tracks[ti], r.end(), -r.duration, &[]);
        }
    }
    Ok(())
}

/// Takes clips that use `media` out of a timeline, nested ones included.
pub(super) fn drop_media(t: &mut crate::timeline::Timeline, media: &[cl_core::MediaId]) {
    for t in &mut t.tracks {
        t.clips.retain_mut(|c| match &mut c.kind {
            ClipKind::Media(m) => !media.contains(&m.media),
            ClipKind::Sticker(s) => s.media.is_none_or(|m| !media.contains(&m)),
            ClipKind::Compound(cc) => {
                let had = cc.timeline.clips().next().is_some();
                drop_media(&mut cc.timeline, media);
                !had || cc.timeline.clips().next().is_some()
            }
            _ => true,
        });
        super::tidy_transitions(t);
    }
}
