//! What moves along with an edit: linked partners, clips attached to the main
//! track, and clips that would end up on top of each other.

use super::trim::trim_start_raw;
use super::{frame, free_track, main_layout, natural_kind, not_found};
use crate::error::EditError;
use crate::project::Project;
use crate::timeline::{Clip, Track, TrackKind};
use cl_core::{ClipId, ClipLinkId, Time, TimeRange, TrackId};
use std::collections::{HashMap, HashSet};

/// The timeline before a command.
#[derive(Debug, Default)]
pub(super) struct Layout {
    pub starts: HashMap<ClipId, Time>,
    pub ranges: HashMap<ClipId, (TrackId, TimeRange)>,
    pub main: Vec<(ClipId, TimeRange)>,
    pub nonempty: HashSet<TrackId>,
    pub magnet: bool,
    pub arranged: bool,
}

/// What a command tells [`super::normalize`] about its intent.
#[derive(Debug, Default)]
pub(super) struct Ctx {
    /// Where clips were. `starts` says where a clip's *content* was: a clip
    /// that lost its beginning counts as if it had begun later.
    pub before: Layout,
    /// Clips edited on purpose without their linked partners: the offset they
    /// have when the command is done is the one to keep.
    pub loose: HashSet<ClipId>,
    /// Clips whose track was picked automatically (the only ones "arrange
    /// layers" may put elsewhere).
    pub auto: HashSet<ClipId>,
    pub head_trimmed: HashSet<ClipId>,
    pub notices: Vec<String>,
}

impl Ctx {
    pub fn new(p: &Project) -> Self {
        let mut cx = Self::default();
        cx.before.nonempty = p.timeline.tracks.iter().filter(|t| !t.clips.is_empty()).map(|t| t.id).collect();
        cx.before.magnet = p.settings.edit.magnet;
        cx.before.arranged = p.settings.arrange_layers;
        cx.rebase(p);
        cx
    }

    /// Takes the present state as the one before.
    pub fn rebase(&mut self, p: &Project) {
        for t in &p.timeline.tracks {
            for c in &t.clips {
                self.before.starts.insert(c.id, c.start);
                self.before.ranges.insert(c.id, (t.id, c.range()));
            }
        }
        self.before.main = main_layout(p);
        self.head_trimmed.clear();
    }

    /// Clips that are new, or moved without their partners, count from where
    /// the command put them.
    pub fn adopt(&mut self, p: &Project) {
        for c in p.timeline.clips() {
            if self.loose.contains(&c.id) || !self.before.starts.contains_key(&c.id) {
                self.before.starts.insert(c.id, c.start);
            }
        }
    }

    /// `id` lost (or got back) `by` of its beginning.
    pub fn head_moved(&mut self, id: ClipId, by: Time) {
        if let Some(s) = self.before.starts.get_mut(&id) {
            *s += by;
            self.head_trimmed.insert(id);
        }
    }

    pub fn notice(&mut self, text: &str) {
        if !self.notices.iter().any(|n| n == text) {
            self.notices.push(text.to_owned());
        }
    }
}

/// `ids` with the other clips of their groups.
pub(super) fn expand_groups(p: &Project, ids: &[ClipId]) -> Vec<ClipId> {
    let mut v: Vec<ClipId> = Vec::new();
    for id in ids {
        let group = p.timeline.group_of(*id).map_or(&[][..], |g| &g.clips);
        for c in std::iter::once(id).chain(group) {
            if !v.contains(c) && p.timeline.clip(*c).is_some() {
                v.push(*c);
            }
        }
    }
    v
}

/// `id` and the clips linked to it (only `id` when `unlinked`).
pub(super) fn members(p: &Project, id: ClipId, unlinked: bool) -> Vec<ClipId> {
    let mut v = vec![id];
    if !unlinked && let Some(l) = p.timeline.clip(id).and_then(|c| c.link) {
        v.extend(p.timeline.clips().filter(|c| c.link == Some(l) && c.id != id).map(|c| c.id));
    }
    v
}

/// Like `locate_unlocked` for a clip that is edited because of its link.
pub(super) fn locate_member(p: &Project, id: ClipId, asked: ClipId) -> Result<(usize, usize), EditError> {
    let (ti, ci) = p.timeline.locate(id).ok_or_else(|| not_found("clip", id))?;
    if p.timeline.tracks[ti].locked {
        return Err(if id == asked { EditError::Locked } else { EditError::LinkedLocked });
    }
    Ok((ti, ci))
}

/// Shifts everything on `tracks` that starts at or after `from`, together with
/// linked partners elsewhere, by `delta`.
pub(super) fn ripple(p: &mut Project, tracks: &[usize], from: Time, delta: Time, except: &[ClipId]) {
    let mut ids: HashSet<ClipId> = HashSet::new();
    let mut links: HashSet<ClipLinkId> = HashSet::new();
    for ti in tracks {
        for c in p.timeline.tracks[*ti].clips.iter().filter(|c| c.start >= from && !except.contains(&c.id)) {
            ids.insert(c.id);
            links.extend(c.link);
        }
    }
    for t in p.timeline.tracks.iter_mut().filter(|t| !t.locked) {
        let mut moved = false;
        for c in &mut t.clips {
            if ids.contains(&c.id) || (!except.contains(&c.id) && c.link.is_some_and(|l| links.contains(&l))) {
                c.start = (c.start + delta).max(Time::ZERO);
                moved = true;
            }
        }
        if moved {
            t.sort();
        }
    }
}

/// Keeps linked clips together after the command and the magnet moved some of
/// them.
pub(super) fn settle_links(p: &mut Project, cx: &Ctx) -> Result<(), EditError> {
    struct Member {
        ti: usize,
        ci: usize,
        shift: Time,
        /// Preferred leader: the main track cannot follow anyone.
        main: bool,
    }
    let mut links: HashMap<ClipLinkId, Vec<Member>> = HashMap::new();
    let magnet = p.settings.edit.magnet;
    for (ti, t) in p.timeline.tracks.iter().enumerate() {
        for (ci, c) in t.clips.iter().enumerate() {
            let Some(l) = c.link else { continue };
            let was = cx.before.starts.get(&c.id).copied().unwrap_or(c.start);
            let m = Member { ti, ci, shift: c.start - was, main: t.is_main && magnet };
            links.entry(l).or_default().push(m);
        }
    }
    let fr = frame(p);
    let mut touched: HashSet<usize> = HashSet::new();
    for group in links.values() {
        let Some(lead) = group.iter().max_by_key(|m| (m.main, m.shift.abs())) else { continue };
        for m in group {
            let by = lead.shift - m.shift;
            if by == Time::ZERO {
                continue;
            }
            let t = &mut p.timeline.tracks[m.ti];
            if t.locked {
                return Err(EditError::LinkedLocked);
            }
            touched.insert(m.ti);
            let c = &mut t.clips[m.ci];
            c.start += by;
            if c.start < Time::ZERO {
                // It started ahead of its partner: what is now before zero goes.
                if -c.start <= c.duration - fr {
                    trim_start_raw(c, Time::ZERO);
                } else {
                    c.start = Time::ZERO;
                }
            }
        }
    }
    for ti in touched {
        p.timeline.tracks[ti].sort();
    }
    Ok(())
}

/// Clips over (or under) a main clip that moved follow it.
pub(super) fn follow_main(p: &mut Project, cx: &Ctx) {
    let before = &cx.before;
    let now = main_layout(p);
    let shifts: HashMap<ClipId, (Time, Time)> = now
        .iter()
        .filter_map(|(id, r)| {
            let was = before.starts.get(id)?;
            Some((*id, (r.start - *was, r.start)))
        })
        .filter(|(_, (d, _))| *d != Time::ZERO)
        .collect();
    if shifts.is_empty() {
        return;
    }
    for t in p.timeline.tracks.iter_mut().filter(|t| !t.is_main && !t.locked) {
        let mut moved = false;
        for c in &mut t.clips {
            let Some((d, lead)) = c.attached_to.and_then(|a| shifts.get(&a)) else { continue };
            // Only clips the command itself did not move follow.
            if cx.loose.contains(&c.id) || before.starts.get(&c.id) != Some(&c.start) {
                continue;
            }
            let trimmed = c.attached_to.is_some_and(|a| cx.head_trimmed.contains(&a));
            c.start = (c.start + *d).max(if trimmed { *lead } else { Time::ZERO });
            moved = true;
        }
        if moved {
            t.sort();
        }
    }
}

/// Moves clips that ended up on top of others to a free track. Clips that did
/// not change stay where they are.
pub(super) fn settle_overlaps(p: &mut Project, cx: &Ctx) {
    let mut ti = 0;
    while ti < p.timeline.tracks.len() {
        let t = &p.timeline.tracks[ti];
        let same = |c: &Clip| cx.before.ranges.get(&c.id) == Some(&(t.id, c.range()));
        let hit = t.clips.windows(2).position(|w| w[0].end() > w[1].start);
        let Some(i) = hit.filter(|_| !t.locked) else {
            ti += 1;
            continue;
        };
        let victim = if same(&t.clips[i + 1]) && !same(&t.clips[i]) { i } else { i + 1 };
        let id = t.id;
        let c = p.timeline.tracks[ti].clips.remove(victim);
        let kind = natural_kind(p, &c);
        let dest = free_track(p, kind, c.range(), Some(ti), &[]);
        let d = &mut p.timeline.tracks[dest];
        d.clips.push(c);
        d.sort();
        // A new track may have been added above this one.
        ti = p.timeline.track_index(id).unwrap_or(ti);
    }
}

/// Notes which main clip each other clip belongs to.
pub(super) fn reattach(p: &mut Project) {
    let linkage = p.settings.edit.linkage;
    let main: Vec<(ClipId, TimeRange)> = main_layout(p);
    let on_main: HashSet<ClipLinkId> =
        p.timeline.tracks.iter().filter(|t| t.is_main).flat_map(|t| t.clips.iter().filter_map(|c| c.link)).collect();
    for t in &mut p.timeline.tracks {
        let (is_main, audio) = (t.is_main, t.kind == TrackKind::Audio);
        for c in &mut t.clips {
            // Linked clips follow their partner instead.
            let own = c.link.is_some_and(|l| audio || on_main.contains(&l));
            c.attached_to = if linkage && !is_main && !own {
                let i = main.partition_point(|(_, r)| r.start <= c.start);
                i.checked_sub(1).and_then(|i| main.get(i)).filter(|(_, r)| r.contains(c.start)).map(|(id, _)| *id)
            } else {
                None
            };
        }
    }
}

/// Packs clips onto the free track nearest to the main one: those this command
/// placed by itself, or all when arranging was just turned on. Tracks somebody
/// chose are left alone.
pub(super) fn arrange_layers(p: &mut Project, cx: &Ctx) {
    let Some(mi) = p.timeline.main_index() else { return };
    if cx.before.arranged && cx.auto.is_empty() {
        return;
    }
    // From the track nearest to the main one upward.
    for upper in (0..mi).rev().filter(|i| !p.timeline.tracks[*i].locked).collect::<Vec<_>>() {
        let mut ci = 0;
        while let Some(c) = p.timeline.tracks[upper].clips.get(ci) {
            let (kind, range) = (p.timeline.tracks[upper].kind, c.range());
            let fits = |t: &Track| t.kind == kind && !t.locked && t.is_free(range, &[]);
            let dest = (upper + 1..mi)
                .rev()
                .filter(|_| !cx.before.arranged || cx.auto.contains(&c.id))
                .find(|j| fits(&p.timeline.tracks[*j]));
            let Some(j) = dest else {
                ci += 1;
                continue;
            };
            let c = p.timeline.tracks[upper].clips.remove(ci);
            p.timeline.tracks[j].clips.push(c);
            p.timeline.tracks[j].sort();
        }
    }
}
