//! Model invariants (§7). Returns human readable violations.

use crate::project::Project;
use crate::timeline::{ClipKind, Timeline, TrackKind};
use cl_core::{ClipId, Time};
use std::collections::HashSet;

/// Checks all invariants; an empty result means the project is valid.
pub fn validate(p: &Project) -> Vec<String> {
    let mut v = Vec::new();
    let mains = p.timeline.tracks.iter().filter(|t| t.is_main).count();
    if mains != 1 {
        v.push(format!("expected exactly one main track, found {mains}"));
    }
    if let Some(mi) = p.timeline.main_index() {
        let main = &p.timeline.tracks[mi];
        if main.kind != TrackKind::Video {
            v.push("main track must be a video track".into());
        }
        if p.settings.edit.magnet {
            let mut t = Time::ZERO;
            for c in &main.clips {
                if c.start != t {
                    v.push(format!("main track not gapless at clip {}", c.id));
                    break;
                }
                t = c.end();
            }
        }
    }
    validate_timeline(p, &p.timeline, true, &mut v);
    let mut marker_ids = HashSet::new();
    for m in &p.timeline.markers {
        if !marker_ids.insert(m.id) {
            v.push(format!("duplicate marker {}", m.id));
        }
    }
    v
}

fn validate_timeline(p: &Project, tl: &Timeline, root: bool, v: &mut Vec<String>) {
    let mut ids: HashSet<ClipId> = HashSet::new();
    let mut track_ids = HashSet::new();
    for t in &tl.tracks {
        if !track_ids.insert(t.id) {
            v.push(format!("duplicate track {}", t.id));
        }
        for w in t.clips.windows(2) {
            if w[0].start > w[1].start {
                v.push(format!("clips not sorted on track {}", t.id));
            }
            if w[0].end() > w[1].start {
                v.push(format!("clips {} and {} overlap", w[0].id, w[1].id));
            }
        }
        for c in &t.clips {
            if !ids.insert(c.id) {
                v.push(format!("duplicate clip id {}", c.id));
            }
            if c.duration <= Time::ZERO {
                v.push(format!("clip {} has non-positive duration", c.id));
            }
            if c.start < Time::ZERO {
                v.push(format!("clip {} starts before 0", c.id));
            }
            if !t.accepts(&c.kind) {
                v.push(format!("clip {} kind does not match track {:?}", c.id, t.kind));
            }
            match &c.kind {
                ClipKind::Media(m) => {
                    match p.media.get(&m.media) {
                        None => v.push(format!("clip {} references missing media {}", c.id, m.media)),
                        Some(a) => {
                            let ok = if t.kind == TrackKind::Audio {
                                a.kind == crate::project::MediaKind::Audio || (m.audio_only && a.info.has_audio)
                            } else {
                                a.kind.is_visual() && !m.audio_only
                            };
                            if !ok {
                                v.push(format!("clip {} media kind does not match track", c.id));
                            }
                        }
                    }
                    if m.source_in < Time::ZERO {
                        v.push(format!("clip {} has negative source_in", c.id));
                    }
                }
                ClipKind::Compound(cc) => validate_timeline(p, &cc.timeline, false, v),
                _ => {}
            }
            let mut c2 = c.clone();
            struct K(bool);
            impl crate::visit::AnimVisitor for K {
                fn f32(&mut self, a: &mut crate::anim::Animatable<f32>) {
                    self.0 &= a.is_sorted_unique();
                }
                fn vec2(&mut self, a: &mut crate::anim::Animatable<cl_core::Vec2>) {
                    self.0 &= a.is_sorted_unique();
                }
            }
            let mut k = K(true);
            c2.visit_animatables(&mut k);
            if !k.0 {
                v.push(format!("clip {} keyframes not sorted/unique", c.id));
            }
        }
        for (i, c) in t.clips.iter().enumerate() {
            if let Some(tr) = &c.transition_out {
                match t.clips.get(i + 1) {
                    Some(n) if n.start == c.end() => {
                        if tr.duration > c.duration.min(n.duration) || tr.duration <= Time::ZERO {
                            v.push(format!("transition on {} has invalid duration", c.id));
                        }
                    }
                    _ => v.push(format!("transition on {} has no adjacent clip", c.id)),
                }
            }
        }
    }
    if root {
        let main_ids: HashSet<ClipId> =
            tl.tracks.iter().filter(|t| t.is_main).flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
        for c in tl.clips() {
            if let Some(a) = c.attached_to
                && !main_ids.contains(&a)
            {
                v.push(format!("clip {} attached to non-main clip {a}", c.id));
            }
        }
        for g in &tl.groups {
            for id in &g.clips {
                if !ids.contains(id) {
                    v.push(format!("group {} references missing clip {id}", g.id));
                }
            }
        }
    }
}
