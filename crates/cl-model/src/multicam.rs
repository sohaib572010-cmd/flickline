//! Multi-camera helpers: the angle viewer ("multiview") composition.
//!
//! Multicam segments are ordinary media clips tagged with a
//! [`MulticamRef`](crate::timeline::MulticamRef); switching angles swaps the
//! clip's media and re-derives `source_in` from the group timebase (see
//! `Command::SwitchAngle`). For choosing angles, [`multiview`] builds a
//! display-only project in which every multicam segment shows all of its
//! angles side by side, in sync, laid out by [`grid`].

use crate::project::Project;
use crate::timeline::{Clip, Track, TrackKind};
use cl_core::{Time, Vec2};

/// Grid for `n` angles: `(columns, rows)`.
pub fn grid(n: usize) -> (usize, usize) {
    let cols = (n as f64).sqrt().ceil().max(1.0) as usize;
    (cols, n.div_ceil(cols).max(1))
}

/// Normalized cell rectangle of angle `i` (`[x, y, w, h]` in 0..1 canvas
/// units, origin top-left), shared with the UI overlay.
pub fn cell(i: usize, n: usize) -> [f32; 4] {
    let (cols, rows) = grid(n);
    let size = 1.0 / cols as f32;
    let top = (1.0 - rows as f32 * size) / 2.0;
    [(i % cols) as f32 * size, top + (i / cols) as f32 * size, size, size]
}

/// Display-only project: each multicam segment replaced by a synced grid of
/// all its group's angles. Everything else is omitted (the angle viewer
/// shows only what can be switched). Audio is not meant to be taken from it.
pub fn multiview(p: &Project) -> Project {
    let mut out = p.clone();
    let max_angles = p.timeline.multicam.iter().map(|g| g.angles.len()).max().unwrap_or(0);
    let mut tracks: Vec<Track> = (0..max_angles).map(|_| Track::new(TrackKind::Video)).collect();
    for track in p.timeline.tracks.iter().filter(|t| t.kind == TrackKind::Video && !t.hidden) {
        for seg in track.clips.iter().filter(|c| c.enabled) {
            let Some(m) = seg.media() else { continue };
            let Some(r) = m.multicam else { continue };
            let Some(group) = p.timeline.multicam.iter().find(|g| g.id == r.group) else { continue };
            let Some(active) = group.angles.get(r.angle as usize) else { continue };
            let group_at_start = m.source_in + active.offset;
            let n = group.angles.len();
            for (i, angle) in group.angles.iter().enumerate() {
                let Some(asset) = p.media.get(&angle.media) else { continue };
                let mut start = seg.start;
                let mut dur = seg.duration;
                let mut src = group_at_start - angle.offset;
                if src < Time::ZERO {
                    start += Time::ZERO - src;
                    dur -= Time::ZERO - src;
                    src = Time::ZERO;
                }
                dur = dur.min(asset.info.duration - src);
                if dur <= Time::ZERO {
                    continue;
                }
                let mut c = Clip::from_media(asset, start);
                c.duration = dur;
                let [x, y, w, h] = cell(i, n);
                if let Some(mm) = c.media_mut() {
                    mm.source_in = src;
                    mm.audio.muted = true;
                    mm.visual.scale = crate::anim::Animatable::constant(Vec2::splat(w * 0.985));
                    mm.visual.position = crate::anim::Animatable::constant(Vec2::new(
                        (x + w / 2.0) * 2.0 - 1.0,
                        (y + h / 2.0) * 2.0 - 1.0,
                    ));
                }
                tracks[i].clips.push(c);
            }
        }
    }
    for t in &mut tracks {
        t.sort();
    }
    out.timeline.tracks = tracks;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_layouts() {
        assert_eq!(grid(2), (2, 1));
        assert_eq!(grid(4), (2, 2));
        assert_eq!(grid(5), (3, 2));
        assert_eq!(grid(9), (3, 3));
        // Two angles: side by side, vertically centered.
        assert_eq!(cell(1, 2), [0.5, 0.25, 0.5, 0.5]);
        assert_eq!(cell(3, 4), [0.5, 0.5, 0.5, 0.5]);
    }
}
