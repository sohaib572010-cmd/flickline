//! Command execution (§8). See [`apply`].
//!
//! Commands mutate the project in place; afterwards [`normalize`] enforces the
//! editing semantics shared by all commands (main-track magnet compaction,
//! linkage, transition clamping, empty-track cleanup, arrange layers) and the
//! result is validated. On any error the project is restored exactly.

mod captions;
mod compound;
mod place;
mod sync;
mod trim;

use crate::command::{Command, PlaceMode, TrackFlags, TrackTarget};
use crate::error::EditError;
use crate::json::{KfOp, keyframe_op, merge_patch};
use crate::patch::{Diff, Dirty, EntityChange, StatePatch, diff, entity_changes};
use crate::project::{MediaKind, MediaStatus, Project};
use crate::spans;
use crate::timeline::{Clip, ClipGroup, ClipKind, MediaClip, MulticamGroup, Track, TrackKind};
use crate::validate::validate;
use cl_core::{ClipId, ClipLinkId, GroupId, Time, TimeRange};
use std::collections::{HashMap, HashSet};
use sync::Ctx;
use trim::{clamp_fades, split_clip};

/// Result of applying a command.
#[derive(Debug, Clone)]
pub struct Applied {
    pub label: String,
    pub forward: StatePatch,
    pub backward: StatePatch,
    pub changes: Vec<EntityChange>,
    pub dirty: Dirty,
    pub undoable: bool,
    /// Side effects worth telling the user.
    pub notices: Vec<String>,
}

/// Applies `cmd` to `p`. On error `p` is left unchanged.
pub fn apply(p: &mut Project, cmd: &Command) -> Result<Applied, EditError> {
    let before = p.clone();
    let r = apply_from(&before, p, cmd);
    if r.is_err() {
        *p = before;
    }
    r
}

/// Applies `cmd` to `p`, a copy of `before`. On error `p` is unusable.
pub(crate) fn apply_from(before: &Project, p: &mut Project, cmd: &Command) -> Result<Applied, EditError> {
    let mut notices = Vec::new();
    exec(p, cmd, &mut notices)?;
    check(p)?;
    let Diff { forward, backward, dirty } = diff(before, p);
    let changes = entity_changes(&forward, p);
    let undoable = !forward.is_empty()
        && match cmd {
            // The flags are view state, but turning the magnet on closes gaps.
            Command::SetEditFlags { .. } => !forward.tracks.is_empty(),
            Command::InCompound { command, .. } if matches!(**command, Command::SetEditFlags { .. }) => {
                !forward.tracks.is_empty()
            }
            _ => cmd.is_undoable(),
        };
    Ok(Applied { label: cmd.label(), forward, backward, changes, dirty, undoable, notices })
}

/// Runs `cmds` without computing patches: the preview of a running gesture.
/// Commands that change nothing are fine. On error `p` is unusable.
pub fn apply_uncommitted(p: &mut Project, cmds: &[Command]) -> Result<Vec<String>, EditError> {
    let mut notices = Vec::new();
    for c in cmds {
        match exec(p, c, &mut notices) {
            Ok(()) | Err(EditError::NoOp) => {}
            Err(e) => return Err(e),
        }
    }
    check(p)?;
    Ok(notices)
}

fn check(p: &Project) -> Result<(), EditError> {
    let v = validate(p);
    if v.is_empty() { Ok(()) } else { Err(EditError::Invariant(v)) }
}

fn exec(p: &mut Project, cmd: &Command, notices: &mut Vec<String>) -> Result<(), EditError> {
    if let Command::Batch { commands, .. } = cmd {
        // Parts that change nothing are skipped; the batch only counts as
        // "nothing to do" when all of them are.
        let mut done = commands.is_empty();
        for c in commands {
            match exec(p, c, notices) {
                Ok(()) => done = true,
                Err(EditError::NoOp) => {}
                Err(e) => return Err(e),
            }
        }
        return if done { Ok(()) } else { Err(EditError::NoOp) };
    }
    if let Command::InCompound { path, command } = cmd {
        return exec_inside(p, path, command, notices);
    }
    if !affects_layout(cmd) {
        return exec_one(p, cmd, &mut Ctx::default());
    }
    let mut cx = Ctx::new(p);
    exec_one(p, cmd, &mut cx)?;
    normalize(p, &mut cx)?;
    for n in cx.notices {
        if !notices.contains(&n) {
            notices.push(n);
        }
    }
    Ok(())
}

/// Runs `cmd` with the timeline of the compound clip at the end of `path` in
/// place of the project's.
fn exec_inside(p: &mut Project, path: &[ClipId], cmd: &Command, notices: &mut Vec<String>) -> Result<(), EditError> {
    let Some((id, rest)) = path.split_first() else { return exec(p, cmd, notices) };
    let ClipKind::Compound(cc) = &mut clip_mut(p, *id)?.kind else {
        return Err(EditError::Invalid("not a compound clip".into()));
    };
    let old = cc.timeline.duration();
    let mut outer = std::mem::take(&mut *cc.timeline);
    std::mem::swap(&mut p.timeline, &mut outer);
    let r = exec_inside(p, rest, cmd, notices);
    std::mem::swap(&mut p.timeline, &mut outer);
    let c = clip_mut(p, *id)?;
    let duration = c.duration;
    if let ClipKind::Compound(cc) = &mut c.kind {
        *cc.timeline = outer;
        r?;
        // A clip that shows everything up to the end keeps doing so.
        let new = cc.timeline.duration();
        let shown = cc.inner_time(duration);
        let slack = Time(old.0 / 1_000_000 + 1);
        let end = if shown + slack >= old { new } else { shown.min(new) };
        if new <= cc.source_in {
            cc.source_in = Time::ZERO;
        }
        let want = (end - cc.source_in).scale_f64(1.0 / cc.rate);
        if new > Time::ZERO && (want - duration).0.abs() > slack.0 {
            let mut cx = Ctx::new(p);
            let fr = frame(p);
            let c = clip_mut(p, *id)?;
            let end = c.start + want.max(fr);
            trim::trim_end_raw(c, end);
            let (ti, ci) = locate(p, *id)?;
            let track = &mut p.timeline.tracks[ti];
            let from = track.clips[ci].start + duration;
            if track.clips.get(ci + 1).is_some_and(|n| n.start < end) {
                shift_after(track, from, end - from, &[*id]);
            }
            normalize(p, &mut cx)?;
        }
    }
    Ok(())
}

/// Commands that cannot move, resize, add or remove clips or tracks need no
/// normalization.
fn affects_layout(cmd: &Command) -> bool {
    match cmd {
        Command::SetClipProps { patch, .. } => patch
            .as_object()
            .is_none_or(|o| !o.keys().all(|k| matches!(k.as_str(), "kind" | "name" | "enabled" | "grades"))),
        Command::SetKeyframe { .. }
        | Command::RemoveKeyframe { .. }
        | Command::MoveKeyframe { .. }
        | Command::SetKeyframeInterp { .. }
        | Command::ClearKeyframes { .. }
        | Command::ImportMedia { .. }
        | Command::UpdateMedia { .. }
        | Command::RenameProject { .. }
        | Command::AddMarker { .. }
        | Command::UpdateMarker { .. }
        | Command::RemoveMarker { .. }
        | Command::AddPreset { .. }
        | Command::RemovePreset { .. }
        | Command::SetMediaProps { .. }
        | Command::SetBins { .. }
        | Command::SetNotes { .. }
        | Command::SetTrackAudio { .. } => false,
        _ => true,
    }
}

fn main_layout(p: &Project) -> Vec<(ClipId, TimeRange)> {
    p.timeline.main_index().map_or_default(|mi| p.timeline.tracks[mi].clips.iter().map(|c| (c.id, c.range())).collect())
}

// ---------------------------------------------------------------------------
// helpers

fn frame(p: &Project) -> Time {
    Time::frame_duration(p.settings.fps)
}

fn not_found(what: &str, id: impl std::fmt::Display) -> EditError {
    EditError::NotFound(format!("{what} {id}"))
}

fn locate(p: &Project, id: ClipId) -> Result<(usize, usize), EditError> {
    p.timeline.locate(id).ok_or_else(|| not_found("clip", id))
}

fn locate_unlocked(p: &Project, id: ClipId) -> Result<(usize, usize), EditError> {
    let (ti, ci) = locate(p, id)?;
    if p.timeline.tracks[ti].locked {
        return Err(EditError::Locked);
    }
    Ok((ti, ci))
}

fn clip_mut(p: &mut Project, id: ClipId) -> Result<&mut Clip, EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    Ok(&mut p.timeline.tracks[ti].clips[ci])
}

fn main_idx(p: &Project) -> Result<usize, EditError> {
    p.timeline.main_index().ok_or_else(|| EditError::Invalid("project has no main track".into()))
}

fn media_kind_of(p: &Project, c: &Clip) -> Option<MediaKind> {
    c.media().and_then(|m| p.media.get(&m.media)).map(|a| a.kind)
}

fn natural_kind(p: &Project, c: &Clip) -> TrackKind {
    c.natural_track_kind(media_kind_of(p, c))
}

/// Expands ids with their groups and A/V link partners.
fn expand_ids(p: &Project, ids: &[ClipId]) -> Vec<ClipId> {
    let mut set: Vec<ClipId> = Vec::new();
    let push = |id: ClipId, set: &mut Vec<ClipId>| {
        if !set.contains(&id) {
            set.push(id);
        }
    };
    for id in ids {
        push(*id, &mut set);
    }
    let mut i = 0;
    while i < set.len() {
        let id = set[i];
        if let Some(g) = p.timeline.group_of(id) {
            for c in &g.clips {
                push(*c, &mut set);
            }
        }
        if let Some(link) = p.timeline.clip(id).and_then(|c| c.link) {
            for c in p.timeline.clips().filter(|c| c.link == Some(link)) {
                push(c.id, &mut set);
            }
        }
        i += 1;
    }
    set.retain(|id| p.timeline.clip(*id).is_some());
    set
}

/// Available timeline time before the start / after the end of a clip
/// (`None` = unlimited).
fn handles(p: &Project, c: &Clip) -> (Option<Time>, Option<Time>) {
    match &c.kind {
        ClipKind::Media(m) => {
            let Some(asset) = p.media.get(&m.media) else { return (Some(Time::ZERO), Some(Time::ZERO)) };
            if !asset.is_time_limited() || m.freeze.is_some() {
                return (None, None);
            }
            let after = (asset.info.duration - m.source_in - m.source_duration(c.duration)).max(Time::ZERO);
            let (head, tail) = if m.reversed { (after, m.source_in) } else { (m.source_in, after) };
            (Some(m.speed.reach(head, c.duration, true)), Some(m.speed.reach(tail, c.duration, false)))
        }
        ClipKind::Compound(cc) => {
            let total = cc.timeline.duration();
            let after = (total - cc.inner_time(c.duration)).max(Time::ZERO);
            (Some(cc.source_in.scale_f64(1.0 / cc.rate)), Some(after.scale_f64(1.0 / cc.rate)))
        }
        _ => (None, None),
    }
}

/// Insert position for a new track of `kind`: above the top-most track of
/// the same band (visual), or at the bottom (audio).
fn new_track_position(p: &Project, kind: TrackKind) -> usize {
    let tracks = &p.timeline.tracks;
    if kind == TrackKind::Audio {
        return tracks.len();
    }
    let main = p.timeline.main_index().unwrap_or(tracks.len());
    tracks.iter().take(main + 1).position(|t| t.kind.band() <= kind.band()).unwrap_or(main)
}

fn insert_track(p: &mut Project, kind: TrackKind, index: usize) -> usize {
    let index = index.min(p.timeline.tracks.len());
    p.timeline.tracks.insert(index, Track::new(kind));
    index
}

/// Finds a free unlocked non-main track of `kind` for `range`, preferring the
/// track nearest to `near` (visual overlays above main, audio below), or
/// creates one.
fn free_track(p: &mut Project, kind: TrackKind, range: TimeRange, near: Option<usize>, except: &[ClipId]) -> usize {
    let main = p.timeline.main_index().unwrap_or(0);
    let near = near.unwrap_or(if kind == TrackKind::Audio { main + 1 } else { main });
    let mut candidates: Vec<usize> = p
        .timeline
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == kind && !t.is_main && !t.locked && t.is_free(range, except))
        .map(|(i, _)| i)
        .collect();
    candidates.sort_by_key(|i| (i.abs_diff(near), usize::MAX - i));
    if let Some(i) = candidates.first() {
        return *i;
    }
    let pos = new_track_position(p, kind);
    insert_track(p, kind, pos)
}

/// Ripple-inserts clips into track `ti` at `cut`: later clips shift right.
fn ripple_insert(track: &mut Track, cut: Time, mut clips: Vec<Clip>) {
    let total: Time = clips.iter().fold(Time::ZERO, |a, c| a + c.duration);
    for c in &mut track.clips {
        if c.start >= cut {
            c.start += total;
        }
    }
    let mut t = cut;
    for c in &mut clips {
        c.start = t;
        t += c.duration;
    }
    track.clips.extend(clips);
    track.sort();
}

/// Places a contiguous run of clips (already positioned) on `ti` if free,
/// otherwise on a free track of the same kind.
fn place_or_relocate(p: &mut Project, ti: usize, clips: Vec<Clip>) -> usize {
    if clips.is_empty() {
        return ti;
    }
    let range = clips.iter().map(Clip::range).fold(TimeRange::default(), |a, r| a.union(&r));
    let ids: Vec<ClipId> = clips.iter().map(|c| c.id).collect();
    let t = &p.timeline.tracks[ti];
    let ok = !t.locked
        && clips.iter().all(|c| natural_kind(p, c) == t.kind)
        && clips.iter().all(|c| t.is_free(c.range(), &ids));
    let dest = if ok {
        ti
    } else {
        let kind = clips.first().map_or(TrackKind::Video, |c| natural_kind(p, c));
        free_track(p, kind, range, Some(ti), &ids)
    };
    let track = &mut p.timeline.tracks[dest];
    track.clips.extend(clips);
    track.sort();
    dest
}

fn shift_after(track: &mut Track, from: Time, delta: Time, except: &[ClipId]) {
    for c in &mut track.clips {
        if c.start >= from && !except.contains(&c.id) {
            c.start = (c.start + delta).max(Time::ZERO);
        }
    }
}

fn is_main_magnet(p: &Project, ti: usize) -> bool {
    p.settings.edit.magnet && p.timeline.tracks.get(ti).is_some_and(|t| t.is_main)
}

// ---------------------------------------------------------------------------
// trimming primitives (operate on a clip value)

// ---------------------------------------------------------------------------

fn exec_one(p: &mut Project, cmd: &Command, cx: &mut Ctx) -> Result<(), EditError> {
    match cmd {
        Command::ImportMedia { assets } => {
            for a in assets {
                if p.media.contains_key(&a.id) {
                    return Err(EditError::Invalid(format!("media {} already imported", a.id)));
                }
                p.media.insert(a.id, a.clone());
            }
            Ok(())
        }
        Command::RemoveMedia { ids } => {
            for id in ids {
                if p.media.shift_remove(id).is_none() {
                    return Err(not_found("media", id));
                }
            }
            place::drop_media(&mut p.timeline, ids);
            Ok(())
        }
        Command::RelinkMedia { id, path, content_hash } => {
            let a = p.media.get_mut(id).ok_or_else(|| not_found("media", id))?;
            a.path.clone_from(path);
            a.content_hash.clone_from(content_hash);
            a.status = MediaStatus::Ok;
            Ok(())
        }
        Command::UpdateMedia { asset } => {
            let a = p.media.get_mut(&asset.id).ok_or_else(|| not_found("media", asset.id))?;
            *a = asset.clone();
            Ok(())
        }
        Command::InsertClips { at, track, clips, mode } => {
            place::insert_clips(p, *at, *track, clips.clone(), *mode, cx)
        }
        Command::PasteClips { at, lanes, groups, mode } => place::paste_clips(p, *at, lanes, groups, *mode, cx),
        Command::CreateMulticam { group, at, track, audio_angle, replace } => {
            create_multicam(p, group, *at, *track, *audio_angle, replace, cx)
        }
        Command::SwitchAngle { clip, angle, at } => switch_angle(p, *clip, *angle, *at, cx),
        Command::MoveClips { ids, delta, track, mode, unlinked } => {
            place::move_clips(p, ids, *delta, *track, *mode, *unlinked, cx)
        }
        Command::TrimClip { id, edge, new_time, ripple, unlinked } => {
            trim::trim_clip(p, *id, *edge, *new_time, (*ripple, *unlinked), cx)
        }
        Command::RollEdit { left, right, cut, unlinked } => trim::roll_edit(p, *left, *right, *cut, *unlinked, cx),
        Command::SlideClip { id, delta, unlinked } => trim::slide_clip(p, *id, *delta, *unlinked, cx),
        Command::SplitCaption { id, offset, at } => captions::split_caption(p, *id, *offset, *at),
        Command::SetTimes { items } => captions::set_times(p, items),
        Command::MergeCaptions { ids } => captions::merge_captions(p, ids),
        Command::SlipClip { id, delta, unlinked } => trim::slip_clip(p, *id, *delta, *unlinked),
        Command::Split { time, scope, unlinked } => trim::split(p, *time, scope, *unlinked, cx),
        Command::DeleteClips { ids, ripple, unlinked } => place::delete_clips(p, ids, *ripple, *unlinked),
        Command::DeleteRange { start, end, ripple } => place::delete_range(p, *start, *end, *ripple, cx),
        Command::InsertTime { at, duration } => place::insert_time(p, *at, *duration, cx),
        Command::CloseGaps { track, at } => place::close_gaps(p, *track, *at),
        Command::DeleteLeft { time, ids, unlinked } => trim::delete_side(p, *time, ids, true, *unlinked, cx),
        Command::DeleteRight { time, ids, unlinked } => trim::delete_side(p, *time, ids, false, *unlinked, cx),
        Command::SetClipProps { id, patch } => set_clip_props(p, *id, patch),
        Command::SetKeyframe { clip, path, t, value, interp } => {
            kf(p, *clip, path, KfOp::Set { t: *t, value: *value, interp: *interp })
        }
        Command::RemoveKeyframe { clip, path, keyframe } => kf(p, *clip, path, KfOp::Remove { id: *keyframe }),
        Command::MoveKeyframe { clip, path, keyframe, t } => kf(p, *clip, path, KfOp::Move { id: *keyframe, t: *t }),
        Command::SetKeyframeInterp { clip, path, keyframe, interp } => {
            kf(p, *clip, path, KfOp::Interp { id: *keyframe, interp: *interp })
        }
        Command::ClearKeyframes { clip, path } => kf(p, *clip, path, KfOp::Clear),
        Command::SetSpeed { id, speed, unlinked } => {
            for m in trim::free_members(p, *id, *unlinked)? {
                trim::set_speed(p, m, speed)?;
            }
            Ok(())
        }
        Command::SetTransition { clip, transition } => {
            let (ti, ci) = locate_unlocked(p, *clip)?;
            let track = &p.timeline.tracks[ti];
            if let Some(tr) = transition {
                let sound = tr.kind_id.starts_with("audio.");
                if track.kind != (if sound { TrackKind::Audio } else { TrackKind::Video }) {
                    return Err(EditError::Invalid("this transition does not fit that track".into()));
                }
                let c = &track.clips[ci];
                let adjacent = track.clips.get(ci + 1).is_some_and(|n| n.start == c.end());
                if !adjacent {
                    return Err(EditError::Invalid("transition needs an adjacent next clip".into()));
                }
            }
            p.timeline.tracks[ti].clips[ci].transition_out.clone_from(transition);
            Ok(())
        }
        Command::ApplyTransitionToAll { track, transition } => {
            let t = p.timeline.track_mut(*track).ok_or_else(|| not_found("track", track))?;
            if t.locked {
                return Err(EditError::Locked);
            }
            let n = t.clips.len();
            for i in 0..n.saturating_sub(1) {
                if t.clips[i].end() == t.clips[i + 1].start {
                    t.clips[i].transition_out = Some(transition.clone());
                }
            }
            Ok(())
        }
        Command::Group { ids } => {
            let mut seen = HashSet::new();
            let there = |id: &ClipId| p.timeline.clip(*id).is_some();
            let ids: Vec<ClipId> = ids.iter().copied().filter(|id| seen.insert(*id) && there(id)).collect();
            if ids.len() < 2 {
                return Err(EditError::Invalid("select at least two clips to group".into()));
            }
            for g in &mut p.timeline.groups {
                g.clips.retain(|c| !ids.contains(c));
            }
            p.timeline.groups.push(ClipGroup { id: GroupId::new(), clips: ids });
            Ok(())
        }
        Command::Ungroup { group } => {
            let before = p.timeline.groups.len();
            p.timeline.groups.retain(|g| g.id != *group);
            if before == p.timeline.groups.len() { Err(not_found("group", group)) } else { Ok(()) }
        }
        Command::CreateCompound { ids } => compound::create_compound(p, ids),
        Command::ExplodeCompound { id } => compound::explode_compound(p, *id, cx),
        Command::SeparateAudio { id } => separate_audio(p, *id),
        Command::SetEnabled { ids, enabled } => {
            for id in expand_ids(p, ids) {
                clip_mut(p, id)?.enabled = *enabled;
            }
            Ok(())
        }
        Command::Freeze { clip, at, duration, unlinked } => trim::freeze(p, *clip, *at, *duration, *unlinked, cx),
        Command::Reverse { ids, unlinked } => {
            for id in if *unlinked { ids.clone() } else { expand_ids(p, ids) } {
                if let Some(m) = clip_mut(p, id)?.media_mut() {
                    m.reversed = !m.reversed;
                }
            }
            Ok(())
        }
        Command::ReplaceClipMedia { clip, media } => compound::replace_media(p, *clip, *media),
        Command::PasteAttributes { ids, source, mask } => {
            for id in ids {
                compound::paste_attributes(p, *id, source, *mask)?;
            }
            Ok(())
        }
        Command::ApplyToAll { source, mask } => {
            let (ti, ci) = locate(p, *source)?;
            let src = p.timeline.tracks[ti].clips[ci].clone();
            let targets: Vec<ClipId> =
                p.timeline.tracks[ti].clips.iter().filter(|c| c.id != src.id).map(|c| c.id).collect();
            for id in targets {
                compound::paste_attributes(p, id, &src, *mask)?;
            }
            Ok(())
        }
        Command::AddTrack { kind, index } => {
            let pos = index.unwrap_or_else(|| new_track_position(p, *kind));
            insert_track(p, *kind, pos);
            Ok(())
        }
        Command::RemoveTrack { id } => {
            let ti = p.timeline.track_index(*id).ok_or_else(|| not_found("track", id))?;
            if p.timeline.tracks[ti].is_main {
                return Err(EditError::Invalid("the main track cannot be deleted".into()));
            }
            if p.timeline.tracks[ti].locked {
                return Err(EditError::Locked);
            }
            p.timeline.tracks.remove(ti);
            Ok(())
        }
        Command::SetTrackFlags { id, flags } => {
            let t = p.timeline.track_mut(*id).ok_or_else(|| not_found("track", id))?;
            let TrackFlags { locked, hidden, muted, solo, name, height, color } = flags;
            if let Some(v) = locked {
                t.locked = *v;
            }
            if let Some(v) = hidden {
                t.hidden = *v;
            }
            if let Some(v) = muted {
                t.muted = *v;
            }
            if let Some(v) = solo {
                t.solo = *v;
            }
            if let Some(h) = height {
                t.height = (*h > 0).then(|| (*h).clamp(24, 240));
            }
            if let Some(c) = color {
                t.color = (!c.is_empty()).then(|| c.clone());
            }
            if let Some(n) = name {
                t.name = if n.trim().is_empty() { None } else { Some(n.trim().to_owned()) };
            }
            Ok(())
        }
        Command::ReorderTrack { id, index } => {
            let ti = p.timeline.track_index(*id).ok_or_else(|| not_found("track", id))?;
            let t = p.timeline.tracks.remove(ti);
            // Pictures stay above the main track, sound below it.
            let main = p.timeline.tracks.iter().position(|t| t.is_main);
            let idx = match main {
                None => ti,
                Some(m) if t.kind == TrackKind::Audio => (*index).clamp(m + 1, p.timeline.tracks.len()),
                Some(m) => (*index).min(m),
            };
            p.timeline.tracks.insert(idx, t);
            Ok(())
        }
        Command::AddMarker { marker } => {
            if p.timeline.markers.iter().any(|m| m.id == marker.id) {
                return Err(EditError::Invalid("duplicate marker id".into()));
            }
            p.timeline.markers.push(marker.clone());
            p.timeline.markers.sort_by_key(|m| (m.time, m.id));
            Ok(())
        }
        Command::UpdateMarker { marker } => {
            let m = p
                .timeline
                .markers
                .iter_mut()
                .find(|m| m.id == marker.id)
                .ok_or_else(|| not_found("marker", marker.id))?;
            *m = marker.clone();
            m.time = m.time.max(Time::ZERO);
            p.timeline.markers.sort_by_key(|m| (m.time, m.id));
            Ok(())
        }
        Command::RemoveMarker { id } => {
            let n = p.timeline.markers.len();
            p.timeline.markers.retain(|m| m.id != *id);
            if n == p.timeline.markers.len() { Err(not_found("marker", id)) } else { Ok(()) }
        }
        Command::SetProjectSettings { settings } => {
            if settings.fps.num <= 0 || settings.fps.den <= 0 {
                return Err(EditError::Invalid("frame rate must be positive".into()));
            }
            if settings.canvas.width < 16
                || settings.canvas.height < 16
                || settings.canvas.width > 8192
                || settings.canvas.height > 8192
            {
                return Err(EditError::Invalid("canvas size out of range".into()));
            }
            if ![44_100, 48_000, 96_000].contains(&settings.sample_rate) {
                return Err(EditError::Invalid("unsupported sample rate".into()));
            }
            p.settings = settings.clone();
            Ok(())
        }
        Command::SetEditFlags { flags } => {
            p.settings.edit = *flags;
            Ok(())
        }
        Command::RenameProject { name } => {
            let n = name.trim();
            if n.is_empty() {
                return Err(EditError::Invalid("project name cannot be empty".into()));
            }
            n.clone_into(&mut p.name);
            Ok(())
        }
        Command::AddPreset { preset } => {
            p.presets.retain(|x| x.id != preset.id);
            p.presets.push(preset.clone());
            Ok(())
        }
        Command::RemovePreset { id } => {
            let n = p.presets.len();
            p.presets.retain(|x| x.id != *id);
            if n == p.presets.len() { Err(not_found("preset", id)) } else { Ok(()) }
        }
        Command::SetMediaProps { ids, patch } => {
            let text = |v: &String| (!v.trim().is_empty()).then(|| v.trim().to_owned());
            for id in ids {
                let a = p.media.get_mut(id).ok_or_else(|| not_found("media", id))?;
                if let Some(n) = patch.name.as_ref().and_then(text) {
                    a.name = n;
                }
                if let Some(b) = &patch.bin {
                    a.bin = text(b).filter(|b| p.bins.iter().any(|x| x.id == *b));
                }
                if let Some(l) = &patch.label {
                    a.label = text(l);
                }
                if patch.clear_marks {
                    a.marks = None;
                }
                a.marks = patch.marks.or(a.marks);
                if let Some(s) = &patch.subclips {
                    a.subclips.clone_from(s);
                }
            }
            Ok(())
        }
        Command::SetBins { bins } => {
            p.bins.clone_from(bins);
            let ids: HashSet<&str> = bins.iter().map(|b| b.id.as_str()).collect();
            for b in &mut p.bins {
                b.parent = b.parent.take().filter(|x| ids.contains(x.as_str()) && *x != b.id);
            }
            // What lay in a removed folder is not lost.
            for a in p.media.values_mut() {
                a.bin = a.bin.take().filter(|b| ids.contains(b.as_str()));
            }
            Ok(())
        }
        Command::SetNotes { notes } => {
            p.notes.clone_from(notes);
            Ok(())
        }
        Command::SetTrackAudio { id, audio } => {
            if audio.duck.is_some_and(|d| d.source == *id || p.timeline.track(d.source).is_none()) {
                return Err(EditError::Invalid("a track cannot duck under itself".into()));
            }
            let t = p.timeline.track_mut(*id).ok_or_else(|| not_found("track", id))?;
            t.volume_db = audio.volume_db.clamp(-60.0, 12.0);
            t.pan = audio.pan.clamp(-1.0, 1.0);
            t.audio_fx.clone_from(&audio.fx);
            t.duck = audio.duck;
            Ok(())
        }
        Command::InCompound { .. } | Command::Batch { .. } => Err(EditError::Invalid("nested batch".into())),
    }
}

fn kf(p: &mut Project, id: ClipId, path: &str, op: KfOp) -> Result<(), EditError> {
    let c = clip_mut(p, id)?;
    let op = match op {
        KfOp::Move { id, t } => KfOp::Move { id, t: t.clamp_to(Time::ZERO, c.duration) },
        op => op,
    };
    if let KfOp::Set { t, .. } = op
        && t > c.duration
    {
        return Err(EditError::Invalid("keyframe after clip end".into()));
    }
    let mut v = serde_json::to_value(&*c).map_err(|e| EditError::Invalid(e.to_string()))?;
    keyframe_op(&mut v, path, op)?;
    let new: Clip = serde_json::from_value(v).map_err(|e| EditError::Invalid(e.to_string()))?;
    *c = new;
    Ok(())
}

/// Text invariants: styles in range, spans in order and in step with the text.
fn tidy_text(old: &ClipKind, new: &mut ClipKind, patch: &serde_json::Value) {
    let (before, content, style, spans) = match (old, new) {
        (ClipKind::Text(o), ClipKind::Text(n)) => (&o.content, &n.content, &mut n.style, &mut n.spans),
        (ClipKind::Caption(o), ClipKind::Caption(n)) => {
            // Word times belong to the words they were made for.
            if spans::words(&o.text).len() != spans::words(&n.text).len() && patch.pointer("/kind/wordTimes").is_none()
            {
                n.word_times.clear();
            }
            (&o.text, &n.text, &mut n.style, &mut n.spans)
        }
        _ => return,
    };
    style.sanitize();
    // Find & replace, caption lists and scripts change only the text.
    if before != content && !spans.is_empty() && patch.pointer("/kind/spans").is_none() {
        let (at, removed, inserted) = spans::text_change(before, content);
        spans::shift_spans(spans, at, removed, inserted);
    }
    spans::normalize_spans(content.chars().count() as u32, spans);
}

fn set_clip_props(p: &mut Project, id: ClipId, patch: &serde_json::Value) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = &p.timeline.tracks[ti].clips[ci];
    let mut v = serde_json::to_value(c).map_err(|e| EditError::Invalid(e.to_string()))?;
    let kind_tag = v.get("kind").and_then(|k| k.get("type")).cloned();
    merge_patch(&mut v, patch);
    let mut new: Clip =
        serde_json::from_value(v).map_err(|e| EditError::Invalid(format!("bad property patch: {e}")))?;
    let new_tag = serde_json::to_value(&new.kind).ok().and_then(|k| k.get("type").cloned());
    if new.id != c.id || new.start != c.start || new.duration != c.duration || new_tag != kind_tag {
        return Err(EditError::Invalid("id, start, duration and clip type cannot be patched".into()));
    }
    tidy_text(&c.kind, &mut new.kind, patch);
    // A text is called after what it says until the user renames it.
    if patch.get("name").is_none()
        && let (Some(old), Some(content)) = (c.text_content(), new.text_content())
        && old != content
        && captions::is_text_name(&c.name, old)
    {
        new.name = captions::text_name(content);
    }
    if let Some(vis) = new.visual_mut() {
        vis.rotate90 %= 4;
        vis.opacity.base = vis.opacity.base.clamp(0.0, 1.0);
        vis.motion_blur = if vis.motion_blur.is_finite() { vis.motion_blur.clamp(0.0, 2.0) } else { 0.0 };
    }
    clamp_fades(&mut new);
    p.timeline.tracks[ti].clips[ci] = new;
    Ok(())
}

/// Magnet reorder: inserts `clips` (positioned by their desired start) into
/// the gapless main track at the cut nearest to the first clip's start.
fn main_reorder_insert(track: &mut Track, mut clips: Vec<Clip>) {
    track.sort();
    // Compact remaining clips.
    let mut t = Time::ZERO;
    for c in &mut track.clips {
        c.start = t;
        t += c.duration;
    }
    clips.sort_by_key(|c| c.start);
    let target = clips.first().map_or(Time::ZERO, |c| c.start);
    let idx = track.clips.iter().filter(|c| c.start + Time(c.duration.0 / 2) < target).count();
    let cut = if idx == 0 { Time::ZERO } else { track.clips[idx - 1].end() };
    ripple_insert(track, cut, clips);
}

fn separate_audio(p: &mut Project, id: ClipId) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let m = c.media().ok_or_else(|| EditError::Invalid("only media clips have audio".into()))?;
    let asset = p.media.get(&m.media).ok_or_else(|| not_found("media", m.media))?;
    if asset.kind != MediaKind::Video || !asset.info.has_audio {
        return Err(EditError::Invalid("clip has no embedded audio".into()));
    }
    if m.audio.muted && c.link.is_some() {
        return Err(EditError::NoOp);
    }
    let link = ClipLinkId::new();
    let mut am = MediaClip::new(m.media);
    am.audio_only = true;
    am.source_in = m.source_in;
    am.speed = m.speed.clone();
    am.reversed = m.reversed;
    am.freeze = m.freeze;
    am.audio = m.audio.clone();
    am.audio.muted = false;
    let mut audio = Clip::new(c.name.clone(), c.start, c.duration, ClipKind::Media(am));
    audio.link = Some(link);
    audio.enabled = c.enabled;
    {
        let v = &mut p.timeline.tracks[ti].clips[ci];
        v.link = Some(link);
        if let Some(vm) = v.media_mut() {
            vm.audio.muted = true;
        }
    }
    let dest = free_track(p, TrackKind::Audio, audio.range(), None, &[]);
    let t = &mut p.timeline.tracks[dest];
    t.clips.push(audio);
    t.sort();
    Ok(())
}

fn create_multicam(
    p: &mut Project,
    group: &MulticamGroup,
    at: Time,
    track: TrackTarget,
    audio_angle: Option<u32>,
    replace: &[ClipId],
    cx: &mut Ctx,
) -> Result<(), EditError> {
    if group.angles.len() < 2 {
        return Err(EditError::Invalid("a multicam clip needs at least two angles".into()));
    }
    if p.timeline.multicam.iter().any(|g| g.id == group.id) {
        return Err(EditError::Invalid("multicam group already exists".into()));
    }
    for a in &group.angles {
        let m = p.media.get(&a.media).ok_or_else(|| not_found("media", a.media))?;
        if m.kind != MediaKind::Video {
            return Err(EditError::Invalid(format!("{} is not a video", m.name)));
        }
    }
    let (g0, g1) = group.span(&p.media);
    if g1 <= g0 {
        return Err(EditError::Invalid("angles have no duration".into()));
    }
    if !replace.is_empty() {
        place::delete_clips(p, replace, false, false)?;
    }
    // Start on the first angle that has footage at the group's start.
    let covers = |i: usize, g: Time| {
        let a = &group.angles[i];
        let d = p.media.get(&a.media).map_or(Time::ZERO, |m| m.info.duration);
        g >= a.offset && g < a.offset + d
    };
    let first = (0..group.angles.len()).find(|&i| covers(i, g0)).unwrap_or(0);
    let angle = &group.angles[first];
    let asset = p.media.get(&angle.media).ok_or_else(|| not_found("media", angle.media))?;
    let mut seg = Clip::from_media(asset, at);
    seg.name.clone_from(&angle.name);
    seg.duration = g1 - g0;
    if let Some(m) = seg.media_mut() {
        m.source_in = g0 - angle.offset;
        m.multicam = Some(crate::timeline::MulticamRef { group: group.id, angle: first as u32 });
        // Program audio comes from the master audio clip, not the cut angles.
        m.audio.muted = audio_angle.is_some();
    }
    let seg_id = seg.id;
    p.timeline.multicam.push(group.clone());
    place::insert_clips(p, at, track, vec![seg], PlaceMode::Auto, cx)?;
    // The magnet may have moved the segment: align the master audio to where
    // it actually landed.
    let placed = p.timeline.clips().find(|c| c.id == seg_id).map_or(at, |c| c.start);
    let audio = audio_angle.and_then(|j| group.angles.get(j as usize)).and_then(|a| {
        let asset = p.media.get(&a.media)?;
        asset.info.has_audio.then(|| {
            let mut am = MediaClip::new(a.media);
            am.audio_only = true;
            Clip::new(format!("{} (audio)", a.name), placed + (a.offset - g0), asset.info.duration, ClipKind::Media(am))
        })
    });
    if let Some(a) = audio {
        let dest = free_track(p, TrackKind::Audio, a.range(), None, &[]);
        let t = &mut p.timeline.tracks[dest];
        t.clips.push(a);
        t.sort();
    }
    Ok(())
}

fn switch_angle(p: &mut Project, id: ClipId, angle: u32, at: Option<Time>, cx: &mut Ctx) -> Result<(), EditError> {
    let fr = frame(p);
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let m = c.media().ok_or_else(|| EditError::Invalid("not a multicam clip".into()))?;
    let r = m.multicam.ok_or_else(|| EditError::Invalid("not a multicam clip".into()))?;
    let group =
        p.timeline.multicam.iter().find(|g| g.id == r.group).ok_or_else(|| not_found("multicam group", r.group))?;
    let (Some(cur), Some(new)) = (group.angles.get(r.angle as usize), group.angles.get(angle as usize)) else {
        return Err(EditError::Invalid("no such angle".into()));
    };
    if angle == r.angle {
        return Err(EditError::NoOp);
    }
    let (cur_off, new) = (cur.offset, new.clone());
    let asset = p.media.get(&new.media).ok_or_else(|| not_found("media", new.media))?.clone();
    // Cut first when switching in the middle of the clip.
    let target = match at {
        Some(t) if t >= c.start + fr && t <= c.end() - fr => {
            let cut = trim::across(p, t, &[id], false)?;
            trim::split_at(p, t, &cut, cx)?.first().copied().unwrap_or(id)
        }
        _ => id,
    };
    let clip = clip_mut(p, target)?;
    let start_in_group = clip.media().map_or(Time::ZERO, |m| m.source_in) + cur_off;
    let source_in = start_in_group - new.offset;
    if source_in < Time::ZERO || source_in >= asset.info.duration {
        return Err(EditError::Invalid(format!("{} has no footage at this point", new.name)));
    }
    clip.name.clone_from(&new.name);
    if let Some(m) = clip.media_mut() {
        m.media = new.media;
        m.source_in = source_in;
        m.multicam = Some(crate::timeline::MulticamRef { group: r.group, angle });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// normalization

/// Transitions need a next clip that touches, and fit into both. Returns
/// whether one was removed.
fn tidy_transitions(t: &mut Track) -> bool {
    let mut removed = false;
    for i in 0..t.clips.len() {
        let next = t.clips.get(i + 1).map(|c| (c.start, c.duration));
        let video = matches!(t.kind, TrackKind::Video | TrackKind::Audio);
        let c = &mut t.clips[i];
        match next.filter(|(s, _)| video && *s == c.end()) {
            None => removed |= c.transition_out.take().is_some(),
            Some((_, nd)) => {
                let max = c.duration.min(nd);
                if let Some(tr) = &mut c.transition_out {
                    tr.duration = tr.duration.clamp_to(Time::from_millis(100).min(max), max);
                }
            }
        }
    }
    removed
}

/// Enforces editing semantics after a command.
fn normalize(p: &mut Project, cx: &mut Ctx) -> Result<(), EditError> {
    settle(p, cx)?;
    if p.settings.arrange_layers {
        sync::arrange_layers(p, cx);
    }
    let ids: HashSet<_> = p.timeline.tracks.iter().map(|t| t.id).collect();
    for t in &mut p.timeline.tracks {
        t.duck = t.duck.filter(|d| ids.contains(&d.source));
        if tidy_transitions(t) {
            cx.notice("Transition removed");
        }
    }
    // Remove tracks this edit emptied (explicitly added empty tracks stay).
    p.timeline.tracks.retain(|t| t.is_main || !t.clips.is_empty() || !cx.before.nonempty.contains(&t.id));
    // Groups and links hygiene.
    let ids: HashSet<ClipId> = p.timeline.clips().map(|c| c.id).collect();
    for g in &mut p.timeline.groups {
        g.clips.retain(|c| ids.contains(c));
    }
    p.timeline.groups.retain(|g| g.clips.len() >= 2);
    let mut link_count: HashMap<ClipLinkId, usize> = HashMap::new();
    for l in p.timeline.clips().filter_map(|c| c.link) {
        *link_count.entry(l).or_default() += 1;
    }
    for c in p.timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        c.link = c.link.filter(|l| link_count.get(l).is_some_and(|n| *n > 1));
    }
    Ok(())
}

/// Puts everything a command did not place itself where it belongs.
fn settle(p: &mut Project, cx: &mut Ctx) -> Result<(), EditError> {
    for t in &mut p.timeline.tracks {
        t.sort();
    }
    if p.timeline.main_index().is_none() {
        let pos = p.timeline.tracks.iter().position(|t| t.kind == TrackKind::Audio).unwrap_or(p.timeline.tracks.len());
        p.timeline.tracks.insert(pos, Track::main());
    }
    cx.adopt(p);
    // The magnet closes gaps when this command touched the main track or has
    // just turned the magnet on. Undo can bring gaps back while the magnet is
    // on; an unrelated edit must not close them.
    if p.settings.edit.magnet
        && (!cx.before.magnet || main_layout(p) != cx.before.main)
        && let Some(mi) = p.timeline.main_index()
    {
        let mut t = Time::ZERO;
        for c in &mut p.timeline.tracks[mi].clips {
            c.start = t;
            t += c.duration;
        }
    }
    sync::settle_links(p, cx)?;
    if p.settings.edit.linkage {
        sync::follow_main(p, cx);
        // Followers may have partners of their own.
        sync::settle_links(p, cx)?;
    }
    sync::settle_overlaps(p, cx);
    sync::reattach(p);
    Ok(())
}

#[cfg(test)]
mod tests;
