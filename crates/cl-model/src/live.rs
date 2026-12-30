//! Live edits: what a running gesture (drag, slider, typing) looks like,
//! without touching the committed project.
//!
//! While a gesture runs, the engine renders [`LiveSession::view`]: the base
//! project with the gesture's commands applied. The commands always describe
//! the *whole* gesture relative to the base, so a lost or late update can
//! never accumulate. On release the caller commits the same commands once.

use crate::command::Command;
use crate::edit::apply_uncommitted;
use crate::error::EditError;
use crate::project::Project;
use crate::timeline::{Clip, Track, TrackKind};
use cl_core::{ClipId, Time, TrackId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Where a clip sits while a gesture runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ClipPlacement {
    pub id: ClipId,
    pub track: TrackId,
    pub start: Time,
    pub duration: Time,
}

/// A track while a gesture runs (it may have made a new one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LiveTrack {
    pub id: TrackId,
    pub kind: TrackKind,
    pub is_main: bool,
}

/// How the timeline looks while a gesture runs, compared with the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LiveLayout {
    /// Clips that moved, changed length or are new.
    pub placements: Vec<ClipPlacement>,
    /// Clips that are new or changed otherwise than by moving (at most
    /// [`MAX_CHANGED`]).
    pub changed: Vec<Clip>,
    pub removed: Vec<ClipId>,
    /// All tracks from top to bottom, if they are not the project's.
    pub tracks: Option<Vec<LiveTrack>>,
    pub notices: Vec<String>,
}

/// More changed clips than this are only placed, not sent whole.
pub const MAX_CHANGED: usize = 200;

/// Reply to a live update, sent to the UI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LiveReply {
    pub seq: u32,
    /// A newer update (or the end of the gesture) replaced this one.
    pub superseded: bool,
    /// Present if it was asked for and the commands apply.
    pub layout: Option<LiveLayout>,
    /// The commands do not apply; the picture keeps the last valid state.
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LiveSession {
    pub id: u32,
    base: Arc<Project>,
    last_seq: u32,
    commands: Vec<Command>,
    view: Arc<Project>,
}

impl LiveSession {
    pub fn new(id: u32, base: Arc<Project>) -> Self {
        Self { id, view: base.clone(), base, last_seq: 0, commands: Vec::new() }
    }

    /// Replaces the gesture's commands. Returns `None` for a stale `seq`.
    /// On error the previous view is kept.
    pub fn update(
        &mut self,
        seq: u32,
        commands: Vec<Command>,
        want_layout: bool,
    ) -> Result<Option<LiveLayout>, EditError> {
        if seq <= self.last_seq {
            return Ok(None);
        }
        self.last_seq = seq;
        let (view, notices) = Self::build(&self.base, &commands)?;
        self.commands = commands;
        self.view = view;
        let l = if want_layout { layout(&self.base, &self.view) } else { LiveLayout::default() };
        Ok(Some(LiveLayout { notices, ..l }))
    }

    /// The committed project changed under the gesture (a proxy finished, an
    /// import landed): keep the gesture, on top of the new state. If its
    /// commands no longer apply, the plain base is shown until the next update.
    pub fn rebase(&mut self, base: Arc<Project>) {
        self.view = Self::build(&base, &self.commands).map_or_else(|_| base.clone(), |b| b.0);
        self.base = base;
    }

    pub fn view(&self) -> &Arc<Project> {
        &self.view
    }

    pub fn last_seq(&self) -> u32 {
        self.last_seq
    }

    fn build(base: &Arc<Project>, commands: &[Command]) -> Result<(Arc<Project>, Vec<String>), EditError> {
        if commands.is_empty() {
            return Ok((base.clone(), Vec::new()));
        }
        let mut p = Project::clone(base);
        let notices = apply_uncommitted(&mut p, commands)?;
        Ok((Arc::new(p), notices))
    }
}

fn layout(base: &Project, view: &Project) -> LiveLayout {
    let mut before: HashMap<ClipId, (TrackId, &Clip)> =
        base.timeline.tracks.iter().flat_map(|t| t.clips.iter().map(|c| (c.id, (t.id, c)))).collect();
    let mut out = LiveLayout::default();
    for t in &view.timeline.tracks {
        for c in &t.clips {
            let old = before.remove(&c.id);
            if old.is_none_or(|(track, o)| track != t.id || o.start != c.start || o.duration != c.duration) {
                out.placements.push(ClipPlacement { id: c.id, track: t.id, start: c.start, duration: c.duration });
            }
            let same = |o: &Clip| {
                o.duration == c.duration
                    && o.enabled == c.enabled
                    && o.transition_out == c.transition_out
                    && o.kind == c.kind
            };
            if out.changed.len() < MAX_CHANGED && old.is_none_or(|(_, o)| !same(o)) {
                out.changed.push(c.clone());
            }
        }
    }
    out.removed = before.into_keys().collect();
    let ids = |p: &Project| p.timeline.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
    if ids(base) != ids(view) {
        let row = |t: &Track| LiveTrack { id: t.id, kind: t.kind, is_main: t.is_main };
        out.tracks = Some(view.timeline.tracks.iter().map(row).collect());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Edge, TrackTarget};
    use crate::timeline::{ClipKind, StickerClip, TextClip};
    use crate::{Editor, new_project};

    fn text(at: i64) -> Clip {
        Clip::new("t", Time::from_secs(at), Time::from_secs(4), ClipKind::Text(TextClip::new("hi")))
    }

    fn base() -> (Arc<Project>, ClipId) {
        let mut ed = Editor::new(new_project("p"));
        let c = text(0);
        let id = c.id;
        assert!(
            ed.apply(&Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![c],
                mode: Default::default()
            })
            .is_ok()
        );
        (ed.snapshot(), id)
    }

    fn shift(id: ClipId, s: i64) -> Vec<Command> {
        vec![Command::MoveClips {
            ids: vec![id],
            delta: Time::from_secs(s),
            track: None,
            mode: Default::default(),
            unlinked: false,
        }]
    }

    fn start(p: &Project, id: ClipId) -> Option<Time> {
        p.timeline.clip(id).map(|c| c.start)
    }

    #[test]
    fn commands_are_absolute() {
        let (b, id) = base();
        let mut l = LiveSession::new(1, b.clone());
        for s in 1..=5 {
            let u = l.update(s as u32, shift(id, s), true).ok().flatten();
            let pl = u.map_or_default(|u| u.placements);
            assert_eq!(pl.len(), 1);
            assert_eq!(pl[0].start, Time::from_secs(s));
        }
        assert_eq!(start(l.view(), id), Some(Time::from_secs(5)));
        assert_eq!(start(&b, id), Some(Time::ZERO), "the base never changes");
        // A new clip on a track of its own.
        let c = text(5);
        let new = c.id;
        let add =
            Command::InsertClips { at: c.start, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() };
        let mut both = shift(id, 5);
        both.push(add);
        let u = l.update(6, both, true).ok().flatten().unwrap_or_default();
        assert_eq!(u.placements.len(), 2);
        assert_eq!(u.changed.iter().map(|c| c.id).collect::<Vec<_>>(), [new], "a moved clip is not sent whole");
        assert_eq!(u.tracks.map(|t| t.len()), Some(b.timeline.tracks.len() + 1));
        let gone = Command::DeleteClips { ids: vec![id], ripple: false, unlinked: false };
        let u = l.update(7, vec![gone], true).ok().flatten().unwrap_or_default();
        assert_eq!(u.removed, [id]);
        // Back at the origin: nothing differs any more.
        let u = l.update(8, vec![], true).ok().flatten();
        assert_eq!(u.map(|u| u.placements), Some(vec![]));
    }

    #[test]
    fn stale_updates_are_ignored() {
        let (b, id) = base();
        let mut l = LiveSession::new(1, b);
        assert!(l.update(5, shift(id, 5), false).is_ok_and(|u| u.is_some()));
        assert_eq!(l.update(4, shift(id, 1), false), Ok(None));
        assert_eq!(l.update(5, shift(id, 1), false), Ok(None));
        assert_eq!(start(l.view(), id), Some(Time::from_secs(5)));
    }

    #[test]
    fn errors_keep_the_last_view() {
        let (b, id) = base();
        let mut l = LiveSession::new(1, b);
        assert!(l.update(1, shift(id, 2), false).is_ok());
        let bad = vec![Command::SlipClip { id: ClipId::new(), delta: Time::from_secs(1), unlinked: false }];
        assert!(l.update(2, bad, false).is_err());
        assert_eq!(start(l.view(), id), Some(Time::from_secs(2)));
        // The gesture goes on.
        assert!(l.update(3, shift(id, 3), false).is_ok());
        assert_eq!(start(l.view(), id), Some(Time::from_secs(3)));
    }

    #[test]
    fn rebase_keeps_the_gesture() {
        let (b, id) = base();
        let mut l = LiveSession::new(1, b.clone());
        let trim =
            Command::TrimClip { id, edge: Edge::End, new_time: Time::from_secs(2), ripple: false, unlinked: false };
        assert!(l.update(1, vec![trim], false).is_ok());
        let mut ed = Editor::new(Project::clone(&b));
        let s = Clip::new("s", Time::ZERO, Time::from_secs(1), ClipKind::Sticker(StickerClip::new("x")));
        let sid = s.id;
        assert!(
            ed.apply(&Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![s],
                mode: Default::default()
            })
            .is_ok()
        );
        l.rebase(ed.snapshot());
        assert_eq!(l.view().timeline.clip(id).map(|c| c.duration), Some(Time::from_secs(2)));
        assert!(l.view().timeline.clip(sid).is_some());
    }
}
