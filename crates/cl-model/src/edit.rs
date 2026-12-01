//! Command execution (§8). See [`apply`].
//!
//! Commands mutate the project in place; afterwards [`normalize`] enforces the
//! editing semantics shared by all commands (main-track magnet compaction,
//! linkage, transition clamping, empty-track cleanup, arrange layers) and the
//! result is validated. On any error the project is restored exactly.

use crate::command::{AttrMask, Command, Edge, SplitScope, TrackFlags, TrackTarget};
use crate::error::EditError;
use crate::json::{KfOp, keyframe_op, merge_patch};
use crate::patch::{Diff, Dirty, EntityChange, StatePatch, diff, entity_changes};
use crate::project::{MediaKind, MediaStatus, Project};
use crate::speed::Speed;
use crate::timeline::{Clip, ClipGroup, ClipKind, CompoundClip, MediaClip, MulticamGroup, Timeline, Track, TrackKind};
use crate::validate::validate;
use cl_core::{ClipId, ClipLinkId, GroupId, Time, TimeRange, TrackId};
use std::collections::{HashMap, HashSet};

/// Result of applying a command.
#[derive(Debug, Clone)]
pub struct Applied {
    pub label: String,
    pub forward: StatePatch,
    pub backward: StatePatch,
    pub changes: Vec<EntityChange>,
    pub dirty: Dirty,
    pub undoable: bool,
}

/// Applies `cmd` to `p`. On error `p` is left unchanged.
pub fn apply(p: &mut Project, cmd: &Command) -> Result<Applied, EditError> {
    let before = p.clone();
    if let Err(e) = exec(p, cmd, &before) {
        *p = before;
        return Err(e);
    }
    let violations = validate(p);
    if !violations.is_empty() {
        *p = before;
        return Err(EditError::Invalid(format!("edit would break invariants: {}", violations.join("; "))));
    }
    let Diff { forward, backward, dirty } = diff(&before, p);
    let changes = entity_changes(&forward, p);
    let undoable = cmd.is_undoable() && !forward.is_empty();
    Ok(Applied { label: cmd.label(), forward, backward, changes, dirty, undoable })
}

fn exec(p: &mut Project, cmd: &Command, before: &Project) -> Result<(), EditError> {
    if let Command::Batch { commands, .. } = cmd {
        for c in commands {
            let snapshot = p.clone();
            exec(p, c, &snapshot)?;
        }
        return Ok(());
    }
    exec_one(p, cmd)?;
    normalize(p, before);
    Ok(())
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
            let rate = m.speed.mean_rate().max(1e-6);
            let src = m.source_duration(c.duration);
            let total = asset.info.duration;
            let before_src = m.source_in;
            let after_src = (total - m.source_in - src).max(Time::ZERO);
            let (head, tail) = if m.reversed { (after_src, before_src) } else { (before_src, after_src) };
            (Some(head.scale_f64(1.0 / rate)), Some(tail.scale_f64(1.0 / rate)))
        }
        ClipKind::Compound(cc) => {
            let total = cc.timeline.duration();
            (Some(cc.source_in), Some((total - cc.source_in - c.duration).max(Time::ZERO)))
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

/// Nearest cut (clip boundary) on the main track to `t`.
fn nearest_main_cut(track: &Track, t: Time) -> Time {
    let mut best = Time::ZERO;
    let mut best_d = t.abs();
    for c in &track.clips {
        for b in [c.start, c.end()] {
            let d = (b - t).abs();
            if d < best_d {
                best = b;
                best_d = d;
            }
        }
    }
    best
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
    let ok = !t.locked && clips.iter().all(|c| t.accepts(&c.kind)) && clips.iter().all(|c| t.is_free(c.range(), &ids));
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

/// Trims the start of `c` to `new_start` (content-preserving: source_in moves).
fn trim_start_raw(c: &mut Clip, new_start: Time) {
    let delta = new_start - c.start;
    if let ClipKind::Media(m) = &mut c.kind
        && m.freeze.is_none()
        && !m.reversed
    {
        m.source_in = (m.source_in + delta.scale_f64(m.speed.mean_rate())).max(Time::ZERO);
    }
    if let ClipKind::Compound(cc) = &mut c.kind {
        cc.source_in = (cc.source_in + delta).max(Time::ZERO);
    }
    c.start = new_start;
    c.duration -= delta;
    c.shift_keyframes(-delta);
    clamp_fades(c);
}

/// Trims the end of `c` to `new_end`.
fn trim_end_raw(c: &mut Clip, new_end: Time) {
    let delta = new_end - c.end();
    if let ClipKind::Media(m) = &mut c.kind
        && m.freeze.is_none()
        && m.reversed
    {
        m.source_in = (m.source_in - delta.scale_f64(m.speed.mean_rate())).max(Time::ZERO);
    }
    c.duration += delta;
    clamp_fades(c);
}

fn clamp_fades(c: &mut Clip) {
    let d = c.duration;
    if let ClipKind::Media(m) = &mut c.kind {
        m.audio.fade_in = m.audio.fade_in.clamp_to(Time::ZERO, d);
        m.audio.fade_out = m.audio.fade_out.clamp_to(Time::ZERO, d - m.audio.fade_in);
        m.audio.beats.retain(|b| *b < d);
    }
}

/// Splits a clip value at absolute time `t` (strictly inside). Returns (left, right).
fn split_clip(c: &Clip, t: Time) -> (Clip, Clip) {
    let rel = t - c.start;
    let mut left = c.clone();
    let mut right = c.clone();
    right.id = ClipId::new();
    if let (ClipKind::Media(lm), ClipKind::Media(rm)) = (&mut left.kind, &mut right.kind) {
        // Curve speed splits into constant-rate parts at each segment's mean rate.
        let src_at = lm.source_time_at(rel, c.duration);
        if let Speed::Curve { preserve_pitch, .. } = lm.speed {
            let total = lm.speed.source_offset(c.duration, c.duration);
            let at = lm.speed.source_offset(rel, c.duration);
            let lrate = at.0 as f64 / rel.0.max(1) as f64;
            let rrate = (total - at).0 as f64 / (c.duration - rel).0.max(1) as f64;
            lm.speed = Speed::Constant { rate: lrate.clamp(0.1, 100.0), preserve_pitch };
            rm.speed = Speed::Constant { rate: rrate.clamp(0.1, 100.0), preserve_pitch };
        }
        if lm.freeze.is_none() {
            if lm.reversed {
                lm.source_in = src_at;
            } else {
                rm.source_in = src_at;
            }
        }
        lm.audio.fade_out = Time::ZERO;
        rm.audio.fade_in = Time::ZERO;
    }
    if let ClipKind::Compound(rc) = &mut right.kind {
        rc.source_in += rel;
    }
    left.duration = rel;
    left.transition_out = None;
    right.start = t;
    right.duration = c.duration - rel;
    left.crop_keyframes(Time::ZERO, rel);
    right.crop_keyframes(rel, c.duration);
    clamp_fades(&mut left);
    clamp_fades(&mut right);
    (left, right)
}

// ---------------------------------------------------------------------------

fn exec_one(p: &mut Project, cmd: &Command) -> Result<(), EditError> {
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
            for t in &mut p.timeline.tracks {
                t.clips.retain(|c| match &c.kind {
                    ClipKind::Media(m) => !ids.contains(&m.media),
                    ClipKind::Sticker(s) => s.media.is_none_or(|m| !ids.contains(&m)),
                    _ => true,
                });
            }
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
        Command::InsertClips { at, track, clips } => insert_clips(p, *at, *track, clips.clone()),
        Command::CreateMulticam { group, at, track, audio_angle, replace } => {
            create_multicam(p, group, *at, *track, *audio_angle, replace)
        }
        Command::SwitchAngle { clip, angle, at } => switch_angle(p, *clip, *angle, *at),
        Command::MoveClips { ids, delta, track } => move_clips(p, ids, *delta, *track),
        Command::TrimClip { id, edge, new_time, ripple } => trim_clip(p, *id, *edge, *new_time, *ripple),
        Command::RollEdit { left, right, cut } => roll_edit(p, *left, *right, *cut),
        Command::SlipClip { id, delta } => {
            let (ti, ci) = locate_unlocked(p, *id)?;
            let c = p.timeline.tracks[ti].clips[ci].clone();
            let m = c.media().ok_or_else(|| EditError::Invalid("only media clips can be slipped".into()))?;
            let asset = p.media.get(&m.media).ok_or_else(|| not_found("media", m.media))?;
            if !asset.is_time_limited() || m.freeze.is_some() {
                return Err(EditError::NoOp);
            }
            let src = m.source_duration(c.duration);
            let max_in = (asset.info.duration - src).max(Time::ZERO);
            let new_in = (m.source_in + delta.scale_f64(m.speed.mean_rate())).clamp_to(Time::ZERO, max_in);
            if let Some(m) = p.timeline.tracks[ti].clips[ci].media_mut() {
                m.source_in = new_in;
            }
            Ok(())
        }
        Command::Split { time, scope } => split(p, *time, scope),
        Command::DeleteClips { ids, ripple } => delete_clips(p, ids, *ripple),
        Command::DeleteLeft { time, ids } => delete_side(p, *time, ids, true),
        Command::DeleteRight { time, ids } => delete_side(p, *time, ids, false),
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
        Command::SetSpeed { id, speed } => {
            let ids = expand_links(p, *id);
            for cid in ids {
                set_speed(p, cid, speed)?;
            }
            Ok(())
        }
        Command::SetTransition { clip, transition } => {
            let (ti, ci) = locate_unlocked(p, *clip)?;
            let track = &p.timeline.tracks[ti];
            if transition.is_some() {
                if track.kind != TrackKind::Video {
                    return Err(EditError::Invalid("transitions are only supported on video tracks".into()));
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
            let ids: Vec<ClipId> = ids.iter().copied().filter(|id| p.timeline.clip(*id).is_some()).collect();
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
        Command::CreateCompound { ids } => create_compound(p, ids),
        Command::ExplodeCompound { id } => explode_compound(p, *id),
        Command::SeparateAudio { id } => separate_audio(p, *id),
        Command::SetEnabled { ids, enabled } => {
            for id in expand_ids(p, ids) {
                clip_mut(p, id)?.enabled = *enabled;
            }
            Ok(())
        }
        Command::Freeze { clip, at, duration } => freeze(p, *clip, *at, *duration),
        Command::Reverse { ids } => {
            for id in expand_ids(p, ids) {
                if let Some(m) = clip_mut(p, id)?.media_mut() {
                    m.reversed = !m.reversed;
                }
            }
            Ok(())
        }
        Command::ReplaceClipMedia { clip, media } => replace_media(p, *clip, *media),
        Command::PasteAttributes { ids, source, mask } => {
            for id in ids {
                paste_attributes(p, *id, source, *mask)?;
            }
            Ok(())
        }
        Command::ApplyToAll { source, mask } => {
            let (ti, ci) = locate(p, *source)?;
            let src = p.timeline.tracks[ti].clips[ci].clone();
            let targets: Vec<ClipId> =
                p.timeline.tracks[ti].clips.iter().filter(|c| c.id != src.id).map(|c| c.id).collect();
            for id in targets {
                paste_attributes(p, id, &src, *mask)?;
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
            let TrackFlags { locked, hidden, muted, name } = flags;
            if let Some(v) = locked {
                t.locked = *v;
            }
            if let Some(v) = hidden {
                t.hidden = *v;
            }
            if let Some(v) = muted {
                t.muted = *v;
            }
            if let Some(n) = name {
                t.name = if n.trim().is_empty() { None } else { Some(n.trim().to_owned()) };
            }
            Ok(())
        }
        Command::ReorderTrack { id, index } => {
            let ti = p.timeline.track_index(*id).ok_or_else(|| not_found("track", id))?;
            let t = p.timeline.tracks.remove(ti);
            let idx = (*index).min(p.timeline.tracks.len());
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
        Command::Batch { .. } => Err(EditError::Invalid("nested batch".into())),
    }
}

fn expand_links(p: &Project, id: ClipId) -> Vec<ClipId> {
    let link = p.timeline.clip(id).and_then(|c| c.link);
    let mut v = vec![id];
    if let Some(l) = link {
        v.extend(p.timeline.clips().filter(|c| c.link == Some(l) && c.id != id).map(|c| c.id));
    }
    v
}

fn kf(p: &mut Project, id: ClipId, path: &str, op: KfOp) -> Result<(), EditError> {
    let c = clip_mut(p, id)?;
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
    if let Some(vis) = new.visual_mut() {
        vis.rotate90 %= 4;
        vis.opacity.base = vis.opacity.base.clamp(0.0, 1.0);
        vis.motion_blur = if vis.motion_blur.is_finite() { vis.motion_blur.clamp(0.0, 2.0) } else { 0.0 };
    }
    clamp_fades(&mut new);
    p.timeline.tracks[ti].clips[ci] = new;
    Ok(())
}

fn insert_clips(p: &mut Project, at: Time, target: TrackTarget, mut clips: Vec<Clip>) -> Result<(), EditError> {
    if clips.is_empty() {
        return Err(EditError::NoOp);
    }
    let fr = frame(p);
    let mut t = at.max(Time::ZERO);
    for c in &mut clips {
        if p.timeline.clip(c.id).is_some() {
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
        c.start = t;
        t += c.duration;
    }
    let kind = natural_kind(p, &clips[0]);
    if clips.iter().any(|c| natural_kind(p, c) != kind) {
        return Err(EditError::Invalid("inserted clips must share a track kind".into()));
    }
    let main = main_idx(p)?;
    let range = TimeRange::from_bounds(clips[0].start, t);
    let ti = match target {
        TrackTarget::Main => {
            if kind != TrackKind::Video {
                return Err(EditError::Invalid("only video and images can go on the main track".into()));
            }
            main
        }
        TrackTarget::Auto => {
            if kind == TrackKind::Video && p.timeline.tracks[main].clips.is_empty() {
                main
            } else {
                free_track(p, kind, range, None, &[])
            }
        }
        TrackTarget::Existing { id } => {
            let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
            if p.timeline.tracks[ti].locked {
                return Err(EditError::Locked);
            }
            ti
        }
        TrackTarget::NewAbove { id } | TrackTarget::NewBelow { id } => {
            let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
            let pos = if matches!(target, TrackTarget::NewAbove { .. }) { ti } else { ti + 1 };
            insert_track(p, kind, pos)
        }
    };
    if p.timeline.tracks[ti].is_main && kind == TrackKind::Video {
        let magnet = p.settings.edit.magnet;
        let track = &mut p.timeline.tracks[ti];
        if magnet {
            let cut = nearest_main_cut(track, at);
            ripple_insert(track, cut, clips);
            return Ok(());
        }
        if clips.iter().all(|c| track.is_free(c.range(), &[])) {
            track.clips.extend(clips);
            track.sort();
            return Ok(());
        }
        let dest = free_track(p, kind, range, Some(ti), &[]);
        let track = &mut p.timeline.tracks[dest];
        track.clips.extend(clips);
        track.sort();
        return Ok(());
    }
    place_or_relocate(p, ti, clips);
    Ok(())
}

fn move_clips(p: &mut Project, ids: &[ClipId], delta: Time, target: Option<TrackTarget>) -> Result<(), EditError> {
    let ids = expand_ids(p, ids);
    if ids.is_empty() {
        return Err(EditError::NoOp);
    }
    if delta == Time::ZERO && target.is_none() {
        return Err(EditError::NoOp);
    }
    let primary = ids[0];
    let (primary_track, _) = locate_unlocked(p, primary)?;
    let primary_track_id = p.timeline.tracks[primary_track].id;
    // Remove all moved clips, remembering their source tracks.
    let mut moved: Vec<(TrackId, Clip)> = Vec::new();
    for id in &ids {
        let (ti, ci) = locate_unlocked(p, *id)?;
        let tid = p.timeline.tracks[ti].id;
        let c = p.timeline.tracks[ti].clips.remove(ci);
        moved.push((tid, c));
    }
    // Resolve destination for the primary track's clips.
    let mut dest_for_primary: Option<usize> = None;
    let primary_kind =
        moved.iter().find(|(_, c)| c.id == primary).map_or(TrackKind::Video, |(_, c)| natural_kind(p, c));
    if let Some(tt) = target {
        dest_for_primary = Some(match tt {
            TrackTarget::Main => main_idx(p)?,
            TrackTarget::Auto => p.timeline.track_index(primary_track_id).unwrap_or(0),
            TrackTarget::Existing { id } => {
                let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
                if p.timeline.tracks[ti].locked {
                    return Err(EditError::Locked);
                }
                ti
            }
            TrackTarget::NewAbove { id } | TrackTarget::NewBelow { id } => {
                let ti = p.timeline.track_index(id).ok_or_else(|| not_found("track", id))?;
                let pos = if matches!(tt, TrackTarget::NewAbove { .. }) { ti } else { ti + 1 };
                insert_track(p, primary_kind, pos)
            }
        });
    }
    // Group clips per destination track id.
    let mut groups: Vec<(TrackId, Vec<Clip>)> = Vec::new();
    for (tid, mut c) in moved {
        let dest_tid =
            if tid == primary_track_id { dest_for_primary.map_or(tid, |i| p.timeline.tracks[i].id) } else { tid };
        c.start = (c.start + delta).max(Time::ZERO);
        match groups.iter_mut().find(|(t, _)| *t == dest_tid) {
            Some((_, v)) => v.push(c),
            None => groups.push((dest_tid, vec![c])),
        }
    }
    for (tid, mut clips) in groups {
        let ti = p.timeline.track_index(tid).ok_or_else(|| not_found("track", tid))?;
        clips.sort_by_key(|c| c.start);
        let accepts = clips
            .iter()
            .all(|c| p.timeline.tracks[ti].accepts(&c.kind) && natural_kind(p, c) == p.timeline.tracks[ti].kind);
        if !accepts {
            let kind = natural_kind(p, &clips[0]);
            let range = clips.iter().map(Clip::range).fold(TimeRange::default(), |a, r| a.union(&r));
            let dest = free_track(p, kind, range, Some(ti), &[]);
            let track = &mut p.timeline.tracks[dest];
            track.clips.extend(clips);
            track.sort();
            continue;
        }
        if is_main_magnet(p, ti) {
            main_reorder_insert(&mut p.timeline.tracks[ti], clips);
        } else if p.timeline.tracks[ti].is_main {
            let track = &p.timeline.tracks[ti];
            if clips.iter().all(|c| track.is_free(c.range(), &[])) {
                let track = &mut p.timeline.tracks[ti];
                track.clips.extend(clips);
                track.sort();
            } else {
                let range = clips.iter().map(Clip::range).fold(TimeRange::default(), |a, r| a.union(&r));
                let dest = free_track(p, TrackKind::Video, range, Some(ti), &[]);
                let track = &mut p.timeline.tracks[dest];
                track.clips.extend(clips);
                track.sort();
            }
        } else {
            place_or_relocate(p, ti, clips);
        }
    }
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

fn trim_clip(p: &mut Project, id: ClipId, edge: Edge, new_time: Time, ripple: bool) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let fr = frame(p);
    let main_magnet = is_main_magnet(p, ti);
    let track = &p.timeline.tracks[ti];
    let c = track.clips[ci].clone();
    let (head, tail) = handles(p, &c);
    match edge {
        Edge::Start => {
            let reach = c.start - head.unwrap_or(Time::from_secs(3600));
            // With magnet/ripple the clip may grow leftwards; later clips shift.
            let mut lo = if main_magnet || ripple { reach } else { reach.max(Time::ZERO) };
            if !main_magnet && !ripple && ci > 0 {
                lo = lo.max(track.clips[ci - 1].end());
            }
            let hi = c.end() - fr;
            let ns = new_time.clamp_to(lo, hi);
            if ns == c.start {
                return Err(EditError::NoOp);
            }
            let mut nc = c.clone();
            trim_start_raw(&mut nc, ns);
            if ripple && !main_magnet {
                // Ripple start trim: keep the clip's start, pull later clips.
                let delta = ns - c.start;
                nc.start = c.start;
                let track = &mut p.timeline.tracks[ti];
                track.clips[ci] = nc;
                shift_after(track, c.end(), -delta, &[id]);
            } else {
                p.timeline.tracks[ti].clips[ci] = nc;
            }
        }
        Edge::End => {
            let mut hi = tail.map_or(Time::MAX, |t| c.end() + t);
            if !main_magnet
                && !ripple
                && let Some(next) = track.clips.get(ci + 1)
            {
                hi = hi.min(next.start);
            }
            let lo = c.start + fr;
            let ne = new_time.clamp_to(lo, hi);
            if ne == c.end() {
                return Err(EditError::NoOp);
            }
            let mut nc = c.clone();
            trim_end_raw(&mut nc, ne);
            let track = &mut p.timeline.tracks[ti];
            track.clips[ci] = nc;
            if ripple && !main_magnet {
                shift_after(track, c.end(), ne - c.end(), &[id]);
            }
        }
    }
    Ok(())
}

fn roll_edit(p: &mut Project, left: ClipId, right: ClipId, cut: Time) -> Result<(), EditError> {
    let (ti, li) = locate_unlocked(p, left)?;
    let (tj, ri) = locate_unlocked(p, right)?;
    if ti != tj || ri != li + 1 {
        return Err(EditError::Invalid("roll edit needs two adjacent clips".into()));
    }
    let fr = frame(p);
    let l = p.timeline.tracks[ti].clips[li].clone();
    let r = p.timeline.tracks[ti].clips[ri].clone();
    if l.end() != r.start {
        return Err(EditError::Invalid("clips are not adjacent".into()));
    }
    let (_, ltail) = handles(p, &l);
    let (rhead, _) = handles(p, &r);
    let lo = (l.start + fr).max(rhead.map_or(Time::ZERO, |h| r.start - h));
    let hi = (r.end() - fr).min(ltail.map_or(Time::MAX, |t| l.end() + t));
    let cut = cut.clamp_to(lo, hi);
    if cut == l.end() {
        return Err(EditError::NoOp);
    }
    let mut nl = l;
    let mut nr = r;
    trim_end_raw(&mut nl, cut);
    trim_start_raw(&mut nr, cut);
    let track = &mut p.timeline.tracks[ti];
    track.clips[li] = nl;
    track.clips[ri] = nr;
    Ok(())
}

fn split_targets(p: &Project, time: Time, scope: &SplitScope) -> Vec<ClipId> {
    let inside = |c: &Clip| c.start < time && time < c.end();
    match scope {
        SplitScope::Clips { ids } => {
            let ids = expand_ids(p, ids);
            ids.into_iter().filter(|id| p.timeline.clip(*id).is_some_and(inside)).collect()
        }
        SplitScope::Main => p
            .timeline
            .tracks
            .iter()
            .filter(|t| t.is_main && !t.locked)
            .flat_map(|t| t.clips.iter().filter(|c| inside(c)).map(|c| c.id))
            .collect(),
        SplitScope::AllTracks => p
            .timeline
            .tracks
            .iter()
            .filter(|t| !t.locked)
            .flat_map(|t| t.clips.iter().filter(|c| inside(c)).map(|c| c.id))
            .collect(),
    }
}

fn split(p: &mut Project, time: Time, scope: &SplitScope) -> Result<(), EditError> {
    let time = time.snap_to_frame(p.settings.fps);
    let targets = split_targets(p, time, scope);
    if targets.is_empty() {
        return Err(EditError::NoOp);
    }
    // New link ids per old link so split A/V halves stay linked pairwise.
    let mut relink: HashMap<ClipLinkId, ClipLinkId> = HashMap::new();
    for id in targets {
        let (ti, ci) = locate_unlocked(p, id)?;
        let c = p.timeline.tracks[ti].clips[ci].clone();
        let (left, mut right) = split_clip(&c, time);
        if let Some(l) = c.link {
            right.link = Some(*relink.entry(l).or_default());
        }
        let group = p.timeline.group_of(id).map(|g| g.id);
        let rid = right.id;
        let track = &mut p.timeline.tracks[ti];
        track.clips[ci] = left;
        track.clips.insert(ci + 1, right);
        if let Some(g) = group
            && let Some(g) = p.timeline.groups.iter_mut().find(|x| x.id == g)
        {
            g.clips.push(rid);
        }
    }
    Ok(())
}

fn delete_clips(p: &mut Project, ids: &[ClipId], ripple: bool) -> Result<(), EditError> {
    let ids = expand_ids(p, ids);
    if ids.is_empty() {
        return Err(EditError::NoOp);
    }
    let mut removed: Vec<(usize, Clip)> = Vec::new();
    for id in &ids {
        let (ti, ci) = locate_unlocked(p, *id)?;
        removed.push((ti, p.timeline.tracks[ti].clips.remove(ci)));
    }
    if ripple {
        removed.sort_by_key(|(_, c)| std::cmp::Reverse(c.start));
        for (ti, c) in &removed {
            if !is_main_magnet(p, *ti) {
                shift_after(&mut p.timeline.tracks[*ti], c.end(), -c.duration, &[]);
            }
        }
    }
    Ok(())
}

fn delete_side(p: &mut Project, time: Time, ids: &[ClipId], left: bool) -> Result<(), EditError> {
    let time = time.snap_to_frame(p.settings.fps);
    let targets: Vec<ClipId> = if ids.is_empty() {
        p.timeline
            .tracks
            .iter()
            .filter(|t| !t.locked)
            .flat_map(|t| t.clips.iter().filter(|c| c.start < time && time < c.end()).map(|c| c.id))
            .collect()
    } else {
        expand_ids(p, ids)
            .into_iter()
            .filter(|id| p.timeline.clip(*id).is_some_and(|c| c.start < time && time < c.end()))
            .collect()
    };
    if targets.is_empty() {
        return Err(EditError::NoOp);
    }
    for id in targets {
        let (ti, ci) = locate_unlocked(p, id)?;
        let main_magnet = is_main_magnet(p, ti);
        let track = &mut p.timeline.tracks[ti];
        let c = track.clips[ci].clone();
        let mut nc = c.clone();
        if left {
            trim_start_raw(&mut nc, time);
            if !main_magnet && track.is_main {
                // Without magnet the main clip simply loses its head.
            }
        } else {
            trim_end_raw(&mut nc, time);
        }
        track.clips[ci] = nc;
    }
    Ok(())
}

fn set_speed(p: &mut Project, id: ClipId, speed: &Speed) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let main_magnet = is_main_magnet(p, ti);
    let fr = frame(p);
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let m = c.media().ok_or_else(|| EditError::Invalid("speed applies to media clips".into()))?;
    if m.freeze.is_some() {
        return Err(EditError::Invalid("freeze frames have no speed".into()));
    }
    let speed = match speed {
        Speed::Constant { rate, preserve_pitch } => Speed::Constant {
            rate: rate.clamp(crate::speed::MIN_RATE, crate::speed::MAX_RATE),
            preserve_pitch: *preserve_pitch,
        },
        s @ Speed::Curve { .. } => s.clone(),
    };
    let src = m.source_duration(c.duration);
    let new_rate = speed.mean_rate().max(1e-6);
    let new_dur = Time((src.0 as f64 / new_rate).round() as i64).max(fr);
    let mut nc = c.clone();
    if let Some(nm) = nc.media_mut() {
        nm.speed = speed;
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

fn create_compound(p: &mut Project, ids: &[ClipId]) -> Result<(), EditError> {
    let ids = expand_ids(p, ids);
    if ids.is_empty() {
        return Err(EditError::NoOp);
    }
    let mut picked: Vec<(usize, Clip)> = Vec::new();
    for id in &ids {
        let (ti, ci) = locate_unlocked(p, *id)?;
        picked.push((ti, p.timeline.tracks[ti].clips[ci].clone()));
    }
    let start = picked.iter().map(|(_, c)| c.start).min().unwrap_or(Time::ZERO);
    let end = picked.iter().map(|(_, c)| c.end()).max().unwrap_or(Time::ZERO);
    let any_main = picked.iter().any(|(ti, _)| p.timeline.tracks[*ti].is_main);
    let top_visual =
        picked.iter().filter(|(ti, _)| p.timeline.tracks[*ti].kind == TrackKind::Video).map(|(ti, _)| *ti).min();
    // Nested timeline mirrors the source tracks that contribute clips.
    let mut src_tracks: Vec<usize> = picked.iter().map(|(ti, _)| *ti).collect();
    src_tracks.sort_unstable();
    src_tracks.dedup();
    let mut nested = Timeline::default();
    for ti in &src_tracks {
        let src = &p.timeline.tracks[*ti];
        let mut t = Track::new(src.kind);
        t.is_main = src.is_main;
        t.clips = picked
            .iter()
            .filter(|(x, _)| x == ti)
            .map(|(_, c)| {
                let mut c = c.clone();
                c.start -= start;
                c.attached_to = None;
                c.link = None;
                c
            })
            .collect();
        t.sort();
        nested.tracks.push(t);
    }
    let main_track_id = p.timeline.main_index().map(|i| p.timeline.tracks[i].id);
    let anchor_tid = if any_main { main_track_id } else { top_visual.map(|i| p.timeline.tracks[i].id) };
    // Remove originals.
    for t in &mut p.timeline.tracks {
        t.clips.retain(|c| !ids.contains(&c.id));
    }
    for g in &mut p.timeline.groups {
        g.clips.retain(|c| !ids.contains(c));
    }
    let compound = Clip::new(
        "Compound clip",
        start,
        end - start,
        ClipKind::Compound(CompoundClip {
            timeline: Box::new(nested),
            source_in: Time::ZERO,
            visual: Default::default(),
            audio: Default::default(),
        }),
    );
    let ti = match anchor_tid.and_then(|id| p.timeline.track_index(id)) {
        Some(i) => i,
        None => free_track(p, TrackKind::Video, TimeRange::from_bounds(start, end), None, &[]),
    };
    if is_main_magnet(p, ti) {
        let track = &mut p.timeline.tracks[ti];
        let cut = nearest_main_cut(track, start);
        ripple_insert(track, cut, vec![compound]);
    } else {
        place_or_relocate(p, ti, vec![compound]);
    }
    Ok(())
}

fn explode_compound(p: &mut Project, id: ClipId) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let ClipKind::Compound(cc) = &c.kind else {
        return Err(EditError::Invalid("not a compound clip".into()));
    };
    p.timeline.tracks[ti].clips.remove(ci);
    let window = TimeRange::new(cc.source_in, c.duration);
    let offset = c.start - cc.source_in;
    let was_main = p.timeline.tracks[ti].is_main;
    for nt in &cc.timeline.tracks {
        let clips: Vec<Clip> = nt
            .clips
            .iter()
            .filter(|x| x.range().intersects(&window))
            .map(|x| {
                let mut x = x.clone();
                x.id = ClipId::new();
                x.start = (x.start + offset).max(Time::ZERO);
                x
            })
            .collect();
        if clips.is_empty() {
            continue;
        }
        if nt.is_main && was_main {
            let magnet = p.settings.edit.magnet;
            let track = &mut p.timeline.tracks[ti];
            if magnet {
                let cut = clips[0].start;
                ripple_insert(track, cut, clips);
            } else {
                place_or_relocate(p, ti, clips);
            }
        } else {
            let range = clips.iter().map(Clip::range).fold(TimeRange::default(), |a, r| a.union(&r));
            let kind = if nt.is_main { TrackKind::Video } else { nt.kind };
            let dest = free_track(p, kind, range, Some(ti), &[]);
            let track = &mut p.timeline.tracks[dest];
            track.clips.extend(clips);
            track.sort();
        }
    }
    Ok(())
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

fn freeze(p: &mut Project, id: ClipId, at: Time, duration: Time) -> Result<(), EditError> {
    let at = at.snap_to_frame(p.settings.fps);
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let m = c.media().ok_or_else(|| EditError::Invalid("freeze needs a video clip".into()))?;
    if media_kind_of(p, &c) != Some(MediaKind::Video) {
        return Err(EditError::Invalid("freeze needs a video clip".into()));
    }
    if at < c.start || at > c.end() {
        return Err(EditError::Invalid("playhead is outside the clip".into()));
    }
    let duration = if duration <= Time::ZERO { Time::from_secs(3) } else { duration };
    let src = m.source_time_at(at - c.start, c.duration);
    let mut fm = m.clone();
    fm.freeze = Some(src);
    fm.audio = Default::default();
    fm.audio.muted = true;
    fm.speed = Speed::default();
    fm.animation = Default::default();
    let mut frz = Clip::new(format!("{} (freeze)", c.name), at, duration, ClipKind::Media(fm));
    let fd = frz.duration;
    frz.crop_keyframes(Time::ZERO, fd);
    let track = &mut p.timeline.tracks[ti];
    if at > c.start && at < c.end() {
        let (l, r) = split_clip(&c, at);
        track.clips[ci] = l;
        track.clips.insert(ci + 1, r);
    }
    shift_after(track, at, duration, &[]);
    track.clips.push(frz);
    track.sort();
    Ok(())
}

fn create_multicam(
    p: &mut Project,
    group: &MulticamGroup,
    at: Time,
    track: TrackTarget,
    audio_angle: Option<u32>,
    replace: &[ClipId],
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
        delete_clips(p, replace, false)?;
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
    insert_clips(p, at, track, vec![seg])?;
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

fn switch_angle(p: &mut Project, id: ClipId, angle: u32, at: Option<Time>) -> Result<(), EditError> {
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
            let (l, rt) = split_clip(&c, t);
            let rid = rt.id;
            let track = &mut p.timeline.tracks[ti];
            track.clips[ci] = l;
            track.clips.insert(ci + 1, rt);
            rid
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

fn replace_media(p: &mut Project, id: ClipId, media: cl_core::MediaId) -> Result<(), EditError> {
    let asset = p.media.get(&media).ok_or_else(|| not_found("media", media))?.clone();
    let fr = frame(p);
    let c = clip_mut(p, id)?;
    let old_dur = c.duration;
    let name = asset.name.clone();
    let m = c.media_mut().ok_or_else(|| EditError::Invalid("only media clips can be replaced".into()))?;
    m.media = media;
    m.source_in = Time::ZERO;
    m.freeze = None;
    let mut dur = old_dur;
    if asset.is_time_limited() {
        let need = m.speed.source_offset(old_dur, old_dur);
        if need > asset.info.duration {
            dur = Time((asset.info.duration.0 as f64 / m.speed.mean_rate().max(1e-6)) as i64).max(fr);
        }
    }
    c.name = name;
    c.duration = dur;
    clamp_fades(c);
    Ok(())
}

fn paste_attributes(p: &mut Project, id: ClipId, src: &Clip, mask: AttrMask) -> Result<(), EditError> {
    if src.id == id {
        return Ok(());
    }
    let speed_change = {
        let c = clip_mut(p, id)?;
        if let (Some(sv), Some(tv)) = (src.visual().cloned(), c.visual_mut()) {
            if mask.transform {
                tv.position = sv.position;
                tv.scale = sv.scale;
                tv.uniform_scale = sv.uniform_scale;
                tv.rotation = sv.rotation;
                tv.crop = sv.crop;
                tv.flip_h = sv.flip_h;
                tv.flip_v = sv.flip_v;
                tv.rotate90 = sv.rotate90;
                tv.motion_blur = sv.motion_blur;
            }
            if mask.blend {
                tv.opacity = sv.opacity;
                tv.blend_mode = sv.blend_mode;
            }
        }
        let mut speed_change = None;
        match (&src.kind, &mut c.kind) {
            (ClipKind::Media(s), ClipKind::Media(t)) => {
                if mask.mask {
                    t.mask.clone_from(&s.mask);
                    t.chroma_key = s.chroma_key;
                }
                if mask.adjustment {
                    t.adjustment = s.adjustment.clone();
                }
                if mask.filter {
                    t.filter.clone_from(&s.filter);
                }
                if mask.effects {
                    t.effects.clone_from(&s.effects);
                }
                if mask.animation {
                    t.animation = s.animation.clone();
                }
                if mask.audio {
                    let muted = t.audio.muted;
                    let beats = std::mem::take(&mut t.audio.beats);
                    t.audio = s.audio.clone();
                    t.audio.muted = muted;
                    t.audio.beats = beats;
                }
                if mask.speed && t.freeze.is_none() && s.speed != t.speed {
                    speed_change = Some(s.speed.clone());
                }
            }
            (ClipKind::Text(s), ClipKind::Text(t)) => {
                if mask.animation {
                    t.animation = s.animation.clone();
                }
                if mask.effects {
                    t.style = s.style.clone();
                }
            }
            (ClipKind::Sticker(s), ClipKind::Sticker(t)) if mask.animation => t.animation = s.animation.clone(),
            (ClipKind::Adjustment(s), ClipKind::Adjustment(t)) if mask.adjustment => {
                t.adjustment = s.adjustment.clone();
            }
            _ => {}
        }
        clamp_fades(c);
        speed_change
    };
    if let Some(s) = speed_change {
        set_speed(p, id, &s)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// normalization

/// Enforces editing semantics after a command.
pub fn normalize(p: &mut Project, before: &Project) {
    for t in &mut p.timeline.tracks {
        t.sort();
    }
    if p.timeline.main_index().is_none() {
        let pos = p.timeline.tracks.iter().position(|t| t.kind == TrackKind::Audio).unwrap_or(p.timeline.tracks.len());
        p.timeline.tracks.insert(pos, Track::main());
    }
    // 1. Main track magnet compaction.
    if p.settings.edit.magnet
        && let Some(mi) = p.timeline.main_index()
    {
        let mut t = Time::ZERO;
        for c in &mut p.timeline.tracks[mi].clips {
            c.start = t;
            t += c.duration;
        }
    }
    // 2. Linkage: attached clips follow their main clip.
    if p.settings.edit.linkage {
        follow_main(p, before);
    }
    // 3. Re-attach.
    reattach(p);
    // 4. Arrange layers.
    if p.settings.arrange_layers {
        arrange_layers(p);
    }
    // 5. Transitions: require adjacency, clamp duration.
    for t in &mut p.timeline.tracks {
        let n = t.clips.len();
        for i in 0..n {
            let next = t.clips.get(i + 1).map(|c| (c.start, c.duration));
            let c = &mut t.clips[i];
            let keep = t.kind == TrackKind::Video && next.is_some_and(|(s, _)| s == c.end());
            if !keep {
                c.transition_out = None;
            } else if let (Some(tr), Some((_, nd))) = (&mut c.transition_out, next) {
                let max = c.duration.min(nd);
                tr.duration = tr.duration.clamp_to(Time::from_millis(100).min(max), max);
            }
        }
    }
    // 6. Remove tracks this edit emptied (explicitly added empty tracks stay).
    let was_nonempty: HashSet<TrackId> =
        before.timeline.tracks.iter().filter(|t| !t.clips.is_empty()).map(|t| t.id).collect();
    p.timeline.tracks.retain(|t| t.is_main || !t.clips.is_empty() || !was_nonempty.contains(&t.id));
    // 7. Groups and links hygiene.
    let ids: HashSet<ClipId> = p.timeline.clips().map(|c| c.id).collect();
    for g in &mut p.timeline.groups {
        g.clips.retain(|c| ids.contains(c));
    }
    p.timeline.groups.retain(|g| g.clips.len() >= 2);
    let mut link_count: HashMap<ClipLinkId, usize> = HashMap::new();
    for c in p.timeline.clips() {
        if let Some(l) = c.link {
            *link_count.entry(l).or_default() += 1;
        }
    }
    for t in &mut p.timeline.tracks {
        for c in &mut t.clips {
            if c.link.is_some_and(|l| link_count.get(&l).copied().unwrap_or(0) < 2) {
                c.link = None;
            }
        }
    }
}

fn is_attachable(t: &Track) -> bool {
    !t.is_main && t.kind != TrackKind::Audio
}

fn follow_main(p: &mut Project, before: &Project) {
    let Some(mi) = p.timeline.main_index() else { return };
    let before_starts: HashMap<ClipId, Time> = before.timeline.clips().map(|c| (c.id, c.start)).collect();
    let main_delta: HashMap<ClipId, Time> = p.timeline.tracks[mi]
        .clips
        .iter()
        .filter_map(|c| before_starts.get(&c.id).map(|b| (c.id, c.start - *b)))
        .filter(|(_, d)| *d != Time::ZERO)
        .collect();
    if main_delta.is_empty() {
        return;
    }
    let mut relocate: Vec<(usize, ClipId)> = Vec::new();
    for (ti, t) in p.timeline.tracks.iter_mut().enumerate() {
        if !is_attachable(t) || t.locked {
            continue;
        }
        for c in &mut t.clips {
            let Some(anchor) = c.attached_to else { continue };
            let Some(d) = main_delta.get(&anchor) else { continue };
            // Only clips the command itself did not move follow.
            if before_starts.get(&c.id) != Some(&c.start) {
                continue;
            }
            c.start = (c.start + *d).max(Time::ZERO);
            relocate.push((ti, c.id));
        }
        t.sort();
    }
    // Resolve overlaps created by following.
    for (ti, id) in relocate {
        let Some(t) = p.timeline.tracks.get(ti) else { continue };
        let Some(ci) = t.clips.iter().position(|c| c.id == id) else { continue };
        let range = t.clips[ci].range();
        if t.is_free(range, &[id]) {
            continue;
        }
        let c = p.timeline.tracks[ti].clips.remove(ci);
        let kind = p.timeline.tracks[ti].kind;
        let dest = free_track(p, kind, range, Some(ti), &[]);
        let track = &mut p.timeline.tracks[dest];
        track.clips.push(c);
        track.sort();
    }
}

fn reattach(p: &mut Project) {
    let linkage = p.settings.edit.linkage;
    let main: Vec<(ClipId, TimeRange)> = p
        .timeline
        .main_index()
        .map_or_default(|mi| p.timeline.tracks[mi].clips.iter().map(|c| (c.id, c.range())).collect());
    for t in &mut p.timeline.tracks {
        let attachable = is_attachable(t);
        for c in &mut t.clips {
            c.attached_to = if linkage && attachable {
                let i = main.partition_point(|(_, r)| r.start <= c.start);
                i.checked_sub(1).and_then(|i| main.get(i)).filter(|(_, r)| r.contains(c.start)).map(|(id, _)| *id)
            } else {
                None
            };
        }
    }
}

/// Packs overlay clips onto the lowest free track of their kind (towards the
/// main track), mirroring CapCut's "Arrange layers".
fn arrange_layers(p: &mut Project) {
    let Some(mi) = p.timeline.main_index() else { return };
    // Tracks above main, from nearest-to-main upward.
    for upper in (0..mi).rev() {
        let kind = p.timeline.tracks[upper].kind;
        if p.timeline.tracks[upper].locked {
            continue;
        }
        let mut ci = 0;
        while ci < p.timeline.tracks[upper].clips.len() {
            let range = p.timeline.tracks[upper].clips[ci].range();
            // Lower tracks of the same kind are those with index in (upper, mi).
            let dest = (upper + 1..mi).rev().find(|&j| {
                let t = &p.timeline.tracks[j];
                t.kind == kind && !t.locked && t.is_free(range, &[])
            });
            if let Some(j) = dest {
                let c = p.timeline.tracks[upper].clips.remove(ci);
                let t = &mut p.timeline.tracks[j];
                t.clips.push(c);
                t.sort();
            } else {
                ci += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
