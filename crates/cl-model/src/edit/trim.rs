//! Changing where clips begin and end: trim, roll, slip, slide, split, speed
//! and freeze frames. Linked clips always change together.

use super::sync::{Ctx, locate_member, members, ripple};
use super::{expand_ids, frame, handles, is_main_magnet, locate_unlocked, media_kind_of, not_found, shift_after};
use crate::command::{Edge, SplitScope};
use crate::error::EditError;
use crate::project::{MediaKind, Project};
use crate::props::ClipAnimations;
use crate::speed::Speed;
use crate::timeline::{Clip, ClipKind};
use cl_core::{ClipId, ClipLinkId, Time};
use std::collections::HashMap;

/// Trims the start of `c` to `new_start` (content-preserving: source_in moves).
pub(super) fn trim_start_raw(c: &mut Clip, new_start: Time) {
    let delta = new_start - c.start;
    let dur = c.duration;
    match &mut c.kind {
        ClipKind::Media(m) if m.freeze.is_none() => {
            let speed = m.speed.part(delta, dur, dur);
            if !m.reversed {
                let used = m.speed.source_offset(dur, dur) - speed.source_offset(dur - delta, dur - delta);
                m.source_in = (m.source_in + used).max(Time::ZERO);
            }
            m.speed = speed;
        }
        ClipKind::Compound(cc) => cc.source_in = cc.inner_time(delta).max(Time::ZERO),
        ClipKind::Caption(cc) => {
            for w in &mut cc.word_times {
                *w = (*w - delta).max(Time::ZERO);
            }
        }
        _ => {}
    }
    c.start = new_start;
    c.duration -= delta;
    c.shift_keyframes(-delta);
    clamp_fades(c);
}

/// Trims the end of `c` to `new_end`.
pub(super) fn trim_end_raw(c: &mut Clip, new_end: Time) {
    let dur = c.duration;
    let new = new_end - c.start;
    if let ClipKind::Media(m) = &mut c.kind
        && m.freeze.is_none()
    {
        let speed = m.speed.part(Time::ZERO, new, dur);
        if m.reversed {
            let less = m.speed.source_offset(dur, dur) - speed.source_offset(new, new);
            m.source_in = (m.source_in + less).max(Time::ZERO);
        }
        m.speed = speed;
    }
    c.duration = new;
    clamp_fades(c);
}

/// Keeps fades and animations inside the clip.
pub(super) fn clamp_fades(c: &mut Clip) {
    let d = c.duration;
    if let Some(a) = c.audio_mut() {
        a.fade_in = a.fade_in.clamp_to(Time::ZERO, d);
        a.fade_out = a.fade_out.clamp_to(Time::ZERO, d - a.fade_in);
        a.beats.retain(|b| *b < d);
    }
}

/// Shares the animations of a cut clip between its halves: the intro stays
/// with the beginning, the outro with the end.
fn share_animations(left: &mut ClipAnimations, right: &mut ClipAnimations, shorter: Time) {
    left.out = None;
    right.in_ = None;
    if right.combo.as_ref().is_some_and(|c| c.duration >= shorter) {
        right.combo = None;
    }
}

/// Splits a clip value at absolute time `t` (strictly inside). Returns (left, right).
pub(super) fn split_clip(c: &Clip, t: Time) -> (Clip, Clip) {
    let rel = t - c.start;
    let dur = c.duration;
    let mut left = c.clone();
    let mut right = c.clone();
    right.id = ClipId::new();
    match (&mut left.kind, &mut right.kind) {
        (ClipKind::Media(lm), ClipKind::Media(rm)) => {
            if lm.freeze.is_none() {
                let src_at = lm.source_time_at(rel, dur);
                (lm.speed, rm.speed) = (lm.speed.part(Time::ZERO, rel, dur), rm.speed.part(rel, dur, dur));
                if lm.reversed {
                    lm.source_in = src_at;
                } else {
                    rm.source_in = src_at;
                }
            }
            lm.audio.fade_out = Time::ZERO;
            rm.audio.fade_in = Time::ZERO;
        }
        (_, ClipKind::Caption(rc)) => {
            for w in &mut rc.word_times {
                *w = (*w - rel).max(Time::ZERO);
            }
        }
        (ClipKind::Compound(lc), ClipKind::Compound(rc)) => {
            rc.source_in = lc.inner_time(rel);
            lc.audio.fade_out = Time::ZERO;
            rc.audio.fade_in = Time::ZERO;
        }
        _ => {}
    }
    if let (Some(l), Some(r)) = (left.animations_mut(), right.animations_mut()) {
        share_animations(l, r, rel.min(dur - rel));
    }
    left.duration = rel;
    left.transition_out = None;
    right.start = t;
    right.duration = dur - rel;
    left.crop_keyframes(Time::ZERO, rel);
    right.crop_keyframes(rel, dur);
    clamp_fades(&mut left);
    clamp_fades(&mut right);
    (left, right)
}

/// One change of `delta` applied to several clip edges at once.
#[derive(Default)]
struct Edges {
    starts: Vec<ClipId>,
    ends: Vec<ClipId>,
    /// Clips that move as a whole.
    whole: Vec<ClipId>,
    /// Neighbours give way: only the source limits the change.
    rippling: bool,
}

impl Edges {
    /// The nearest possible change to `want`.
    fn limit(&self, p: &Project, want: Time) -> Result<Time, EditError> {
        let fr = frame(p);
        let (mut lo, mut hi) = (-Time::MAX, Time::MAX);
        let mut narrow = |a: Time, b: Time| {
            lo = lo.max(a);
            hi = hi.min(b);
        };
        let gives = |id: ClipId, side: &[ClipId]| side.contains(&id) || self.whole.contains(&id);
        for (list, start, end) in [(&self.starts, true, false), (&self.ends, false, true), (&self.whole, true, true)] {
            for id in list {
                let (ti, ci) = p.timeline.locate(*id).ok_or_else(|| not_found("clip", *id))?;
                let clips = &p.timeline.tracks[ti].clips;
                let c = &clips[ci];
                let (head, tail) = handles(p, c);
                if start && !end {
                    narrow(-head.unwrap_or(Time::from_secs(3600)), c.duration - fr);
                }
                if end && !start {
                    narrow(fr - c.duration, tail.unwrap_or(Time::MAX));
                }
                if start && !self.rippling {
                    match ci.checked_sub(1).map(|i| &clips[i]) {
                        Some(n) if gives(n.id, &self.ends) => {}
                        Some(n) => narrow(n.end() - c.start, Time::MAX),
                        None => narrow(-c.start, Time::MAX),
                    }
                }
                if end
                    && !self.rippling
                    && let Some(n) = clips.get(ci + 1)
                    && !gives(n.id, &self.starts)
                {
                    narrow(-Time::MAX, n.start - c.end());
                }
            }
        }
        let by = if lo > hi { Time::ZERO } else { want.clamp_to(lo, hi) };
        if by == Time::ZERO { Err(EditError::NoOp) } else { Ok(by) }
    }

    fn apply(&self, p: &mut Project, by: Time) {
        for t in &mut p.timeline.tracks {
            for c in &mut t.clips {
                if self.starts.contains(&c.id) {
                    trim_start_raw(c, c.start + by);
                }
                if self.ends.contains(&c.id) {
                    trim_end_raw(c, c.end() + by);
                }
                if self.whole.contains(&c.id) {
                    c.start += by;
                }
            }
            t.sort();
        }
    }
}

/// Members of `id`'s link, all on unlocked tracks.
pub(super) fn free_members(p: &Project, id: ClipId, unlinked: bool) -> Result<Vec<ClipId>, EditError> {
    let ids = members(p, id, unlinked);
    for m in &ids {
        locate_member(p, *m, id)?;
    }
    Ok(ids)
}

pub(super) fn trim_clip(
    p: &mut Project,
    id: ClipId,
    edge: Edge,
    new_time: Time,
    opts: (bool, bool),
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let (is_ripple, unlinked) = opts;
    let ids = free_members(p, id, unlinked)?;
    let (ti, ci) = locate_unlocked(p, id)?;
    let magnet = is_main_magnet(p, ti);
    let c = &p.timeline.tracks[ti].clips[ci];
    let old_end = c.end();
    let start = edge == Edge::Start;
    let want = new_time - if start { c.start } else { old_end };
    let mut e = Edges { rippling: is_ripple || magnet, ..Edges::default() };
    (if start { &mut e.starts } else { &mut e.ends }).clone_from(&ids);
    let by = e.limit(p, want)?;
    let places: Vec<(ClipId, usize, Time, Time)> = ids
        .iter()
        .filter_map(|m| p.timeline.locate(*m).map(|(ti, ci)| (ti, &p.timeline.tracks[ti].clips[ci])))
        .map(|(ti, c)| (c.id, ti, c.start, c.end()))
        .collect();
    e.apply(p, by);
    if start {
        for m in &ids {
            cx.head_moved(*m, by);
        }
    }
    if is_ripple {
        for (m, ti, start_was, end_was) in &places {
            if is_main_magnet(p, *ti) {
                continue;
            }
            let track = &mut p.timeline.tracks[*ti];
            if start {
                // The clip keeps its place and later clips close up.
                if let Some(c) = track.clips.iter_mut().find(|c| c.id == *m) {
                    c.start = *start_was;
                }
                track.sort();
                shift_after(track, *end_was, -by, &ids);
            } else {
                shift_after(track, *end_was, by, &ids);
            }
        }
    }
    if p.settings.edit.ripple_all && (is_ripple || magnet) {
        let tracks: Vec<usize> = (0..p.timeline.tracks.len())
            .filter(|i| !p.timeline.tracks[*i].locked && !is_main_magnet(p, *i) && places.iter().all(|x| x.1 != *i))
            .collect();
        for i in tracks {
            shift_after(&mut p.timeline.tracks[i], old_end, if start { -by } else { by }, &[]);
        }
    }
    Ok(())
}

pub(super) fn roll_edit(
    p: &mut Project,
    left: ClipId,
    right: ClipId,
    cut: Time,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let (ti, li) = locate_unlocked(p, left)?;
    let (tj, ri) = locate_unlocked(p, right)?;
    if ti != tj || ri != li + 1 {
        return Err(EditError::Invalid("roll edit needs two adjacent clips".into()));
    }
    let clips = &p.timeline.tracks[ti].clips;
    if clips[li].end() != clips[ri].start {
        return Err(EditError::Invalid("clips are not adjacent".into()));
    }
    let want = cut - clips[ri].start;
    let e =
        Edges { starts: free_members(p, right, unlinked)?, ends: free_members(p, left, unlinked)?, ..Edges::default() };
    if e.starts.iter().any(|id| e.ends.contains(id)) {
        return Err(EditError::Invalid("the clips are linked to each other".into()));
    }
    let by = e.limit(p, want)?;
    e.apply(p, by);
    for id in &e.starts {
        cx.head_moved(*id, by);
    }
    Ok(())
}

/// Moves a clip between its neighbours, which give and take the time.
pub(super) fn slide_clip(
    p: &mut Project,
    id: ClipId,
    delta: Time,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let mut e = Edges { whole: free_members(p, id, unlinked)?, ..Edges::default() };
    for m in e.whole.clone() {
        let (ti, ci) = locate_unlocked(p, m)?;
        let clips = &p.timeline.tracks[ti].clips;
        let c = &clips[ci];
        let prev = ci.checked_sub(1).map(|i| &clips[i]).filter(|n| n.end() == c.start).map(|n| n.id);
        let next = clips.get(ci + 1).filter(|n| n.start == c.end()).map(|n| n.id);
        if prev.is_none() && is_main_magnet(p, ti) {
            return Err(EditError::Invalid("the first clip of the main track cannot slide".into()));
        }
        for (n, list) in [(prev, &mut e.ends), (next, &mut e.starts)] {
            for id in n.map_or(Ok(vec![]), |n| free_members(p, n, unlinked))? {
                if !list.contains(&id) {
                    list.push(id);
                }
            }
        }
    }
    let by = e.limit(p, delta)?;
    e.apply(p, by);
    for id in &e.starts {
        cx.head_moved(*id, by);
    }
    if unlinked {
        cx.loose.extend(&e.whole);
    }
    Ok(())
}

/// Shows an earlier or later part of the source in the same place.
pub(super) fn slip_clip(p: &mut Project, id: ClipId, delta: Time, unlinked: bool) -> Result<(), EditError> {
    let ids = free_members(p, id, unlinked)?;
    let (mut lo, mut hi) = (-Time::MAX, Time::MAX);
    let mut any = false;
    for m in &ids {
        let (ti, ci) = locate_unlocked(p, *m)?;
        let c = &p.timeline.tracks[ti].clips[ci];
        if !matches!(c.kind, ClipKind::Media(_) | ClipKind::Compound(_)) {
            return Err(EditError::Invalid("only media clips can be slipped".into()));
        }
        if let (Some(head), Some(tail)) = handles(p, c) {
            any = true;
            let back = matches!(&c.kind, ClipKind::Media(m) if m.reversed);
            let (before, after) = if back { (tail, head) } else { (head, tail) };
            lo = lo.max(-before);
            hi = hi.min(after);
        }
    }
    let by = delta.clamp_to(lo, hi.max(lo));
    if !any || by == Time::ZERO {
        return Err(EditError::NoOp);
    }
    for m in &ids {
        let (ti, ci) = locate_unlocked(p, *m)?;
        let total =
            p.timeline.tracks[ti].clips[ci].media().and_then(|m| p.media.get(&m.media)).map(|a| a.info.duration);
        let c = &mut p.timeline.tracks[ti].clips[ci];
        let dur = c.duration;
        match &mut c.kind {
            ClipKind::Media(m) if m.freeze.is_none() => {
                let src = by.scale_f64(m.speed.mean_rate());
                let last = (total.unwrap_or(Time::ZERO) - m.source_duration(dur)).max(Time::ZERO);
                m.source_in =
                    (if m.reversed { m.source_in - src } else { m.source_in + src }).clamp_to(Time::ZERO, last);
            }
            ClipKind::Compound(cc) => cc.source_in = cc.inner_time(by).max(Time::ZERO),
            _ => {}
        }
    }
    Ok(())
}

/// The clips of `ids` (and unless `unlinked` their partners) that lie across
/// `time`.
pub(super) fn across(p: &Project, time: Time, ids: &[ClipId], unlinked: bool) -> Result<Vec<ClipId>, EditError> {
    let mut out: Vec<ClipId> = Vec::new();
    for id in ids {
        for m in members(p, *id, unlinked) {
            let inside = p.timeline.clip(m).is_some_and(|c| c.start < time && time < c.end());
            if inside && !out.contains(&m) {
                locate_member(p, m, *id)?;
                out.push(m);
            }
        }
    }
    Ok(out)
}

fn on_open_tracks(p: &Project, main_only: bool) -> Vec<ClipId> {
    let open = p.timeline.tracks.iter().filter(|t| !t.locked && (t.is_main || !main_only));
    open.flat_map(|t| t.clips.iter().map(|c| c.id)).collect()
}

/// Splits `ids` at `time`. The parts on either side stay linked and grouped.
pub(super) fn split_at(p: &mut Project, time: Time, ids: &[ClipId], cx: &mut Ctx) -> Result<Vec<ClipId>, EditError> {
    let mut relink: HashMap<ClipLinkId, ClipLinkId> = HashMap::new();
    let mut made = Vec::new();
    let mut halves: HashMap<ClipId, ClipId> = HashMap::new();
    for id in ids {
        let (ti, ci) = locate_unlocked(p, *id)?;
        let c = p.timeline.tracks[ti].clips[ci].clone();
        let (left, mut right) = split_clip(&c, time);
        if let Some(l) = c.link {
            right.link = Some(*relink.entry(l).or_default());
        }
        let rid = right.id;
        made.push(rid);
        // The right part counts as if it had been there before.
        cx.before.starts.insert(rid, time);
        halves.insert(*id, rid);
        let track = &mut p.timeline.tracks[ti];
        track.clips[ci] = left;
        track.clips.insert(ci + 1, right);
        if let Some(g) = p.timeline.groups.iter_mut().find(|g| g.clips.contains(id)) {
            g.clips.push(rid);
        }
    }
    // Partners wholly after the cut belong to the right part.
    for c in p.timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        if c.start >= time
            && !made.contains(&c.id)
            && let Some(l) = c.link.and_then(|l| relink.get(&l))
        {
            c.link = Some(*l);
        }
        // So do overlays after the cut.
        if c.start >= time
            && let Some(r) = c.attached_to.and_then(|a| halves.get(&a))
        {
            c.attached_to = Some(*r);
        }
    }
    Ok(made)
}

pub(super) fn split(
    p: &mut Project,
    time: Time,
    scope: &SplitScope,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let time = time.snap_to_frame(p.settings.fps);
    let ids = match scope {
        SplitScope::Clips { ids } if unlinked => ids.clone(),
        SplitScope::Clips { ids } => expand_ids(p, ids),
        SplitScope::Main => on_open_tracks(p, true),
        SplitScope::AllTracks => on_open_tracks(p, false),
    };
    let targets = across(p, time, &ids, unlinked)?;
    if targets.is_empty() {
        return Err(EditError::NoOp);
    }
    split_at(p, time, &targets, cx).map(|_| ())
}

/// Cuts away everything left (or right) of `time`.
pub(super) fn delete_side(
    p: &mut Project,
    time: Time,
    ids: &[ClipId],
    left: bool,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let time = time.snap_to_frame(p.settings.fps);
    let ids = match ids {
        [] => on_open_tracks(p, false),
        ids if unlinked => ids.to_vec(),
        ids => expand_ids(p, ids),
    };
    let targets = across(p, time, &ids, unlinked)?;
    if targets.is_empty() {
        return Err(EditError::NoOp);
    }
    // Where the magnet closes the gap, what else was cut here closes up too.
    let mut closes = Time::ZERO;
    for id in &targets {
        let (ti, ci) = locate_unlocked(p, *id)?;
        if left && is_main_magnet(p, ti) {
            closes = time - p.timeline.tracks[ti].clips[ci].start;
        }
    }
    for id in targets {
        let (ti, ci) = locate_unlocked(p, id)?;
        let magnet = is_main_magnet(p, ti);
        let c = &mut p.timeline.tracks[ti].clips[ci];
        if left {
            cx.head_moved(id, time - c.start);
            trim_start_raw(c, time);
            if !magnet && c.link.is_none() {
                c.start = (c.start - closes).max(Time::ZERO);
            }
        } else {
            trim_end_raw(c, time);
        }
    }
    Ok(())
}

pub(super) fn set_speed(p: &mut Project, id: ClipId, speed: &Speed) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let main_magnet = is_main_magnet(p, ti);
    let fr = frame(p);
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let src = match &c.kind {
        ClipKind::Media(m) if m.freeze.is_some() => {
            return Err(EditError::Invalid("freeze frames have no speed".into()));
        }
        ClipKind::Media(m) => m.source_duration(c.duration),
        ClipKind::Compound(cc) if matches!(speed, Speed::Constant { .. }) => c.duration.scale_f64(cc.rate),
        ClipKind::Compound(_) => return Err(EditError::Invalid("compound clips have one speed throughout".into())),
        _ => return Err(EditError::Invalid("speed applies to media clips".into())),
    };
    let speed = match speed {
        Speed::Constant { rate, preserve_pitch } => Speed::Constant {
            rate: rate.clamp(crate::speed::MIN_RATE, crate::speed::MAX_RATE),
            preserve_pitch: *preserve_pitch,
        },
        s @ Speed::Curve { .. } => s.clone(),
    };
    let new_rate = speed.mean_rate().max(1e-6);
    let new_dur = Time((src.0 as f64 / new_rate).round() as i64).max(fr);
    let mut nc = c.clone();
    match &mut nc.kind {
        ClipKind::Media(m) => m.speed = speed,
        ClipKind::Compound(cc) => cc.rate = new_rate,
        _ => {}
    }
    if c.duration > Time::ZERO {
        nc.scale_keyframes(new_dur.0 as f64 / c.duration.0 as f64);
    }
    nc.duration = new_dur;
    clamp_fades(&mut nc);
    let grow = new_dur - c.duration;
    let track = &mut p.timeline.tracks[ti];
    track.clips[ci] = nc;
    if !main_magnet && grow > Time::ZERO {
        let next_start = track.clips.get(ci + 1).map(|n| n.start);
        if next_start.is_some_and(|s| s < c.start + new_dur) {
            shift_after(track, c.end(), grow, &[id]);
        }
    }
    Ok(())
}

pub(super) fn freeze(
    p: &mut Project,
    id: ClipId,
    at: Time,
    duration: Time,
    unlinked: bool,
    cx: &mut Ctx,
) -> Result<(), EditError> {
    let at = at.snap_to_frame(p.settings.fps);
    let ids = free_members(p, id, unlinked)?;
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let m = c.media().ok_or_else(|| EditError::Invalid("freeze needs a video clip".into()))?;
    if media_kind_of(p, &c) != Some(MediaKind::Video) || m.audio_only {
        return Err(EditError::Invalid("freeze needs a video clip".into()));
    }
    if at < c.start || at > c.end() {
        return Err(EditError::Invalid("playhead is outside the clip".into()));
    }
    let duration = if duration <= Time::ZERO { Time::from_secs(3) } else { duration };
    // At the very end the last visible frame is held.
    let shown = (at - c.start).min(c.duration - frame(p)).max(Time::ZERO);
    let mut fm = m.clone();
    fm.freeze = Some(m.source_time_at(shown, c.duration));
    fm.audio = Default::default();
    fm.audio.muted = true;
    fm.speed = Speed::default();
    fm.animation = Default::default();
    let mut frz = Clip::new(format!("{} (freeze)", c.name), at, duration, ClipKind::Media(fm));
    // The still looks like the clip at that moment.
    let len = c.duration;
    frz.crop_keyframes(shown, shown.max(len));
    frz.crop_keyframes(Time::ZERO, duration);
    if let Some(m) = frz.media_mut() {
        m.audio.beats.clear();
    }
    let cut = across(p, at, &ids, true)?;
    split_at(p, at, &cut, cx)?;
    // Linked sound pauses for as long as the picture stands still.
    ripple(p, &[ti], at, duration, &[]);
    let track = &mut p.timeline.tracks[ti];
    track.clips.push(frz);
    track.sort();
    Ok(())
}
