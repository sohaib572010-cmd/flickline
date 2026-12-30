//! State patches: exact, entity-level differences between two projects.
//!
//! Every command is applied to the live project, then the before/after
//! states are diffed into a forward patch (redo), a backward patch (undo) and
//! UI change records (ADR-0013). This makes `undo(apply(c)) == identity` hold
//! by construction for every command and yields minimal UI patches.

use crate::project::{Bin, MediaAsset, Preset, Project, ProjectSettings};
use crate::props::{AudioFx, Duck};
use crate::timeline::{Clip, ClipGroup, Marker, MulticamGroup, Track, TrackKind};
use cl_core::{ClipId, MediaId, TimeRange, TrackId};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Track metadata without clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TrackHeader {
    pub id: TrackId,
    pub kind: TrackKind,
    pub is_main: bool,
    pub name: Option<String>,
    pub locked: bool,
    pub hidden: bool,
    pub muted: bool,
    pub solo: bool,
    pub height: Option<u16>,
    pub color: Option<String>,
    pub volume_db: f32,
    pub pan: f32,
    pub audio_fx: Vec<AudioFx>,
    pub duck: Option<Duck>,
}

impl TrackHeader {
    pub fn of(t: &Track) -> Self {
        Self {
            id: t.id,
            kind: t.kind,
            is_main: t.is_main,
            name: t.name.clone(),
            locked: t.locked,
            hidden: t.hidden,
            muted: t.muted,
            solo: t.solo,
            height: t.height,
            color: t.color.clone(),
            volume_db: t.volume_db,
            pan: t.pan,
            audio_fx: t.audio_fx.clone(),
            duck: t.duck,
        }
    }

    fn apply_to(&self, t: &mut Track) {
        t.kind = self.kind;
        t.is_main = self.is_main;
        t.name.clone_from(&self.name);
        t.locked = self.locked;
        t.hidden = self.hidden;
        t.muted = self.muted;
        t.solo = self.solo;
        t.height = self.height;
        t.color.clone_from(&self.color);
        t.volume_db = self.volume_db;
        t.pan = self.pan;
        t.audio_fx.clone_from(&self.audio_fx);
        t.duck = self.duck;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ClipChange {
    Set { clip: Clip },
    Remove { id: ClipId },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum TrackChange {
    Full { track: Track },
    Remove { id: TrackId },
    Partial { id: TrackId, header: Option<TrackHeader>, clips: Vec<ClipChange> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum MediaChange {
    Set { asset: MediaAsset },
    Remove { id: MediaId },
}

/// A patch that transforms one project state into another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatePatch {
    pub name: Option<String>,
    pub settings: Option<ProjectSettings>,
    pub media: Vec<MediaChange>,
    pub media_order: Option<Vec<MediaId>>,
    pub tracks: Vec<TrackChange>,
    pub track_order: Option<Vec<TrackId>>,
    pub markers: Option<Vec<Marker>>,
    pub groups: Option<Vec<ClipGroup>>,
    pub presets: Option<Vec<Preset>>,
    pub multicam: Option<Vec<MulticamGroup>>,
    pub bins: Option<Vec<Bin>>,
    pub notes: Option<String>,
}

impl StatePatch {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.settings.is_none()
            && self.media.is_empty()
            && self.media_order.is_none()
            && self.tracks.is_empty()
            && self.track_order.is_none()
            && self.markers.is_none()
            && self.groups.is_none()
            && self.presets.is_none()
            && self.multicam.is_none()
            && self.bins.is_none()
            && self.notes.is_none()
    }

    /// Rough memory footprint used to bound the undo stack.
    pub fn approx_bytes(&self) -> usize {
        let clip_bytes = 1200;
        let mut n = 256;
        for t in &self.tracks {
            n += match t {
                TrackChange::Full { track } => 128 + track.clips.len() * clip_bytes,
                TrackChange::Remove { .. } => 32,
                TrackChange::Partial { clips, .. } => 128 + clips.len() * clip_bytes,
            };
        }
        n += self.media.len() * 1024;
        n += self.markers.as_ref().map_or(0, |m| m.len() * 96);
        n
    }
}

/// UI-facing entity change (normalized store updates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum EntityChange {
    Name {
        name: String,
    },
    Settings {
        settings: ProjectSettings,
    },
    MediaUpsert {
        asset: MediaAsset,
    },
    MediaRemove {
        id: MediaId,
    },
    MediaOrder {
        ids: Vec<MediaId>,
    },
    #[serde(rename_all = "camelCase")]
    TrackUpsert {
        track: TrackHeader,
        clip_ids: Vec<ClipId>,
    },
    TrackRemove {
        id: TrackId,
    },
    TrackOrder {
        ids: Vec<TrackId>,
    },
    #[serde(rename_all = "camelCase")]
    ClipUpsert {
        track_id: TrackId,
        clip: Clip,
    },
    ClipRemove {
        id: ClipId,
    },
    Markers {
        markers: Vec<Marker>,
    },
    Groups {
        groups: Vec<ClipGroup>,
    },
    Multicam {
        groups: Vec<MulticamGroup>,
    },
    Presets {
        presets: Vec<Preset>,
    },
    Bins {
        bins: Vec<Bin>,
    },
    Notes {
        notes: String,
    },
}

/// Time ranges whose rendering may have changed (for cache invalidation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Dirty {
    pub all: bool,
    pub ranges: Vec<TimeRange>,
}

impl Dirty {
    fn add(&mut self, r: TimeRange) {
        if !r.is_empty() {
            self.ranges.push(r);
        }
    }
}

/// Result of diffing two states.
#[derive(Debug, Clone, Default)]
pub struct Diff {
    pub forward: StatePatch,
    pub backward: StatePatch,
    pub dirty: Dirty,
}

/// Computes forward/backward patches between `before` and `after`.
pub fn diff(before: &Project, after: &Project) -> Diff {
    let mut d = Diff::default();
    if before.name != after.name {
        d.forward.name = Some(after.name.clone());
        d.backward.name = Some(before.name.clone());
    }
    if before.settings != after.settings {
        d.forward.settings = Some(after.settings.clone());
        d.backward.settings = Some(before.settings.clone());
        if before.settings.canvas != after.settings.canvas
            || before.settings.background != after.settings.background
            || before.settings.fps != after.settings.fps
        {
            d.dirty.all = true;
        }
    }
    if before.presets != after.presets {
        d.forward.presets = Some(after.presets.clone());
        d.backward.presets = Some(before.presets.clone());
    }
    if before.bins != after.bins {
        d.forward.bins = Some(after.bins.clone());
        d.backward.bins = Some(before.bins.clone());
    }
    if before.notes != after.notes {
        d.forward.notes = Some(after.notes.clone());
        d.backward.notes = Some(before.notes.clone());
    }
    if before.timeline.markers != after.timeline.markers {
        d.forward.markers = Some(after.timeline.markers.clone());
        d.backward.markers = Some(before.timeline.markers.clone());
    }
    if before.timeline.multicam != after.timeline.multicam {
        d.forward.multicam = Some(after.timeline.multicam.clone());
        d.backward.multicam = Some(before.timeline.multicam.clone());
    }
    if before.timeline.groups != after.timeline.groups {
        d.forward.groups = Some(after.timeline.groups.clone());
        d.backward.groups = Some(before.timeline.groups.clone());
    }
    diff_media(before, after, &mut d);
    diff_tracks(before, after, &mut d);
    d
}

fn diff_media(before: &Project, after: &Project, d: &mut Diff) {
    for (id, a) in &before.media {
        match after.media.get(id) {
            None => {
                d.forward.media.push(MediaChange::Remove { id: *id });
                d.backward.media.push(MediaChange::Set { asset: a.clone() });
                d.dirty.all = true;
            }
            Some(b) if b != a => {
                d.forward.media.push(MediaChange::Set { asset: b.clone() });
                d.backward.media.push(MediaChange::Set { asset: a.clone() });
                if a.path != b.path || a.status != b.status {
                    d.dirty.all = true;
                }
            }
            Some(_) => {}
        }
    }
    for (id, b) in &after.media {
        if !before.media.contains_key(id) {
            d.forward.media.push(MediaChange::Set { asset: b.clone() });
            d.backward.media.push(MediaChange::Remove { id: *id });
        }
    }
    let ob: Vec<MediaId> = before.media.keys().copied().collect();
    let oa: Vec<MediaId> = after.media.keys().copied().collect();
    if ob != oa {
        d.forward.media_order = Some(oa);
        d.backward.media_order = Some(ob);
    }
}

fn diff_tracks(before: &Project, after: &Project, d: &mut Diff) {
    let bmap: HashMap<TrackId, &Track> = before.timeline.tracks.iter().map(|t| (t.id, t)).collect();
    let amap: HashMap<TrackId, &Track> = after.timeline.tracks.iter().map(|t| (t.id, t)).collect();
    for t in &before.timeline.tracks {
        match amap.get(&t.id) {
            None => {
                d.forward.tracks.push(TrackChange::Remove { id: t.id });
                d.backward.tracks.push(TrackChange::Full { track: t.clone() });
                for c in &t.clips {
                    d.dirty.add(c.range());
                }
            }
            Some(a) => diff_track(t, a, d),
        }
    }
    for t in &after.timeline.tracks {
        if !bmap.contains_key(&t.id) {
            d.forward.tracks.push(TrackChange::Full { track: t.clone() });
            d.backward.tracks.push(TrackChange::Remove { id: t.id });
            for c in &t.clips {
                d.dirty.add(c.range());
            }
        }
    }
    let ob: Vec<TrackId> = before.timeline.tracks.iter().map(|t| t.id).collect();
    let oa: Vec<TrackId> = after.timeline.tracks.iter().map(|t| t.id).collect();
    if ob != oa {
        d.forward.track_order = Some(oa);
        d.backward.track_order = Some(ob);
        d.dirty.all = true;
    }
}

fn diff_track(b: &Track, a: &Track, d: &mut Diff) {
    let hb = TrackHeader::of(b);
    let ha = TrackHeader::of(a);
    let header_changed = hb != ha;
    if header_changed && (hb.hidden != ha.hidden || hb.muted != ha.muted || hb.solo != ha.solo) {
        for c in b.clips.iter().chain(a.clips.iter()) {
            d.dirty.add(c.range());
        }
    }
    let bclips: HashMap<ClipId, &Clip> = b.clips.iter().map(|c| (c.id, c)).collect();
    let aclips: HashMap<ClipId, &Clip> = a.clips.iter().map(|c| (c.id, c)).collect();
    let mut fwd = Vec::new();
    let mut bwd = Vec::new();
    for c in &b.clips {
        match aclips.get(&c.id) {
            None => {
                fwd.push(ClipChange::Remove { id: c.id });
                bwd.push(ClipChange::Set { clip: c.clone() });
                d.dirty.add(c.range());
            }
            Some(n) if *n != c => {
                fwd.push(ClipChange::Set { clip: (*n).clone() });
                bwd.push(ClipChange::Set { clip: c.clone() });
                d.dirty.add(clip_dirty_range(c));
                d.dirty.add(clip_dirty_range(n));
            }
            Some(_) => {}
        }
    }
    for c in &a.clips {
        if !bclips.contains_key(&c.id) {
            fwd.push(ClipChange::Set { clip: c.clone() });
            bwd.push(ClipChange::Remove { id: c.id });
            d.dirty.add(c.range());
        }
    }
    if header_changed || !fwd.is_empty() {
        d.forward.tracks.push(TrackChange::Partial {
            id: a.id,
            header: header_changed.then(|| ha.clone()),
            clips: fwd,
        });
        d.backward.tracks.push(TrackChange::Partial { id: b.id, header: header_changed.then_some(hb), clips: bwd });
    }
}

/// A clip's dirty range includes its outgoing transition overlap.
fn clip_dirty_range(c: &Clip) -> TimeRange {
    let extra = c.transition_out.as_ref().map_or(cl_core::Time::ZERO, |t| t.duration);
    TimeRange::from_bounds(c.start - extra, c.end() + extra)
}

/// Applies a patch to a project.
pub fn apply_patch(p: &mut Project, patch: &StatePatch) {
    if let Some(n) = &patch.name {
        p.name.clone_from(n);
    }
    if let Some(s) = &patch.settings {
        p.settings = s.clone();
    }
    if let Some(v) = &patch.presets {
        p.presets.clone_from(v);
    }
    if let Some(v) = &patch.bins {
        p.bins.clone_from(v);
    }
    if let Some(v) = &patch.notes {
        p.notes.clone_from(v);
    }
    if let Some(v) = &patch.markers {
        p.timeline.markers.clone_from(v);
    }
    if let Some(v) = &patch.groups {
        p.timeline.groups.clone_from(v);
    }
    if let Some(v) = &patch.multicam {
        p.timeline.multicam.clone_from(v);
    }
    for m in &patch.media {
        match m {
            MediaChange::Set { asset } => {
                p.media.insert(asset.id, asset.clone());
            }
            MediaChange::Remove { id } => {
                p.media.shift_remove(id);
            }
        }
    }
    if let Some(order) = &patch.media_order {
        let pos: HashMap<MediaId, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        p.media.sort_by(|a, _, b, _| pos.get(a).unwrap_or(&usize::MAX).cmp(pos.get(b).unwrap_or(&usize::MAX)));
    }
    for tc in &patch.tracks {
        match tc {
            TrackChange::Full { track } => {
                if let Some(t) = p.timeline.track_mut(track.id) {
                    *t = track.clone();
                } else {
                    p.timeline.tracks.push(track.clone());
                }
            }
            TrackChange::Remove { id } => p.timeline.tracks.retain(|t| t.id != *id),
            TrackChange::Partial { id, header, clips } => {
                if let Some(t) = p.timeline.track_mut(*id) {
                    if let Some(h) = header {
                        h.apply_to(t);
                    }
                    for c in clips {
                        match c {
                            ClipChange::Set { clip } => {
                                if let Some(existing) = t.clips.iter_mut().find(|x| x.id == clip.id) {
                                    *existing = clip.clone();
                                } else {
                                    t.clips.push(clip.clone());
                                }
                            }
                            ClipChange::Remove { id } => t.clips.retain(|x| x.id != *id),
                        }
                    }
                    t.sort();
                }
            }
        }
    }
    if let Some(order) = &patch.track_order {
        let pos: HashMap<TrackId, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        p.timeline.tracks.sort_by_key(|t| pos.get(&t.id).copied().unwrap_or(usize::MAX));
    }
}

/// Builds UI entity changes for a patch that has been applied to `after`.
pub fn entity_changes(patch: &StatePatch, after: &Project) -> Vec<EntityChange> {
    let mut out = Vec::new();
    if let Some(n) = &patch.name {
        out.push(EntityChange::Name { name: n.clone() });
    }
    if let Some(s) = &patch.settings {
        out.push(EntityChange::Settings { settings: s.clone() });
    }
    for m in &patch.media {
        out.push(match m {
            MediaChange::Set { asset } => EntityChange::MediaUpsert { asset: asset.clone() },
            MediaChange::Remove { id } => EntityChange::MediaRemove { id: *id },
        });
    }
    if let Some(o) = &patch.media_order {
        out.push(EntityChange::MediaOrder { ids: o.clone() });
    }
    let mut touched: HashSet<TrackId> = HashSet::new();
    for tc in &patch.tracks {
        match tc {
            TrackChange::Remove { id } => out.push(EntityChange::TrackRemove { id: *id }),
            TrackChange::Full { track } => {
                touched.insert(track.id);
                for c in &track.clips {
                    out.push(EntityChange::ClipUpsert { track_id: track.id, clip: c.clone() });
                }
            }
            TrackChange::Partial { id, clips, .. } => {
                touched.insert(*id);
                for c in clips {
                    out.push(match c {
                        ClipChange::Set { clip } => EntityChange::ClipUpsert { track_id: *id, clip: clip.clone() },
                        ClipChange::Remove { id } => EntityChange::ClipRemove { id: *id },
                    });
                }
            }
        }
    }
    // Removals of clips that moved to another track must not delete the
    // upsert: emit removes first, then upserts.
    out.sort_by_key(|c| match c {
        EntityChange::ClipRemove { .. } | EntityChange::TrackRemove { .. } => 0,
        _ => 1,
    });
    for t in &after.timeline.tracks {
        if touched.contains(&t.id) {
            out.push(EntityChange::TrackUpsert {
                track: TrackHeader::of(t),
                clip_ids: t.clips.iter().map(|c| c.id).collect(),
            });
        }
    }
    if let Some(o) = &patch.track_order {
        out.push(EntityChange::TrackOrder { ids: o.clone() });
    }
    if let Some(m) = &patch.markers {
        out.push(EntityChange::Markers { markers: m.clone() });
    }
    if let Some(g) = &patch.groups {
        out.push(EntityChange::Groups { groups: g.clone() });
    }
    if let Some(g) = &patch.multicam {
        out.push(EntityChange::Multicam { groups: g.clone() });
    }
    if let Some(pr) = &patch.presets {
        out.push(EntityChange::Presets { presets: pr.clone() });
    }
    if let Some(b) = &patch.bins {
        out.push(EntityChange::Bins { bins: b.clone() });
    }
    if let Some(n) = &patch.notes {
        out.push(EntityChange::Notes { notes: n.clone() });
    }
    out
}
