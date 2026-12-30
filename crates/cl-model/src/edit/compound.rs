//! Compound clips, and giving a clip other content or somebody else's look.

use super::place::span;
use super::sync::{Ctx, members};
use super::trim::{clamp_fades, set_speed, trim_end_raw, trim_start_raw};
use super::{
    clip_mut, expand_ids, frame, free_track, is_main_magnet, locate_unlocked, main_reorder_insert, not_found,
    place_or_relocate, ripple_insert, tidy_transitions,
};
use crate::anim::Animatable;
use crate::command::AttrMask;
use crate::error::EditError;
use crate::project::{MediaKind, Project};
use crate::props::{AudioProps, BlendMode, ColorAdjust, Crop, EffectInstance, FilterInstance, Mask, VisualProps};
use crate::timeline::{Clip, ClipKind, CompoundClip, Timeline, Track, TrackKind};
use cl_core::{ClipId, ClipLinkId, Time, TimeRange, Vec2};
use std::collections::HashMap;

pub(super) fn create_compound(p: &mut Project, ids: &[ClipId]) -> Result<(), EditError> {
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
                c
            })
            .collect();
        t.sort();
        tidy_transitions(&mut t);
        nested.tracks.push(t);
    }
    if nested.main_index().is_none() {
        let pos = nested.tracks.iter().position(|t| t.kind == TrackKind::Audio).unwrap_or(nested.tracks.len());
        nested.tracks.insert(pos, Track::main());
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
    let compound = Clip::new("Compound clip", start, end - start, ClipKind::Compound(CompoundClip::new(nested)));
    let ti = match anchor_tid.and_then(|id| p.timeline.track_index(id)) {
        Some(i) => i,
        None => free_track(p, TrackKind::Video, TimeRange::from_bounds(start, end), None, &[]),
    };
    if is_main_magnet(p, ti) {
        let track = &mut p.timeline.tracks[ti];
        main_reorder_insert(track, vec![compound]);
    } else {
        place_or_relocate(p, ti, vec![compound]);
    }
    Ok(())
}

fn map<T: Copy>(a: &mut Animatable<T>, f: impl Fn(T) -> T) {
    a.base = f(a.base);
    for k in &mut a.keyframes {
        k.value = f(k.value);
    }
}

/// Gives a nested clip the look it had through its compound clip. Returns
/// false when part of that look cannot be carried over.
fn compose(parent: &VisualProps, half: Vec2, v: &mut VisualProps) -> bool {
    let (pos, scale, rot, op) = (parent.position.base, parent.scale.base, parent.rotation.base, parent.opacity.base);
    let (sin, cos) = rot.to_radians().sin_cos();
    let flip = Vec2::new(if parent.flip_h { -1.0 } else { 1.0 }, if parent.flip_v { -1.0 } else { 1.0 });
    map(&mut v.position, |q| {
        let (x, y) = (q.x * half.x * scale.x * flip.x, q.y * half.y * scale.y * flip.y);
        Vec2::new(pos.x + (x * cos - y * sin) / half.x, pos.y + (x * sin + y * cos) / half.y)
    });
    let turned = v.rotation.is_animated() || (v.rotation.base.rem_euclid(180.0) > 0.01);
    let even = (scale.x - scale.y).abs() < 1e-4;
    map(&mut v.scale, |q| Vec2::new(q.x * scale.x, q.y * scale.y));
    v.uniform_scale &= even;
    let mirrored = parent.flip_h != parent.flip_v;
    map(&mut v.rotation, |r| rot + if mirrored { -r } else { r });
    map(&mut v.opacity, |o| o * op);
    v.flip_h ^= parent.flip_h;
    v.flip_v ^= parent.flip_v;
    let animated = parent.position.is_animated()
        || parent.scale.is_animated()
        || parent.rotation.is_animated()
        || parent.opacity.is_animated();
    (even || !turned)
        && !animated
        && parent.crop == Crop::default()
        && parent.rotate90 == 0
        && parent.corner_pin.is_none()
        && parent.matte.is_none()
        && parent.blend_mode == BlendMode::Normal
}

/// The same for sound.
fn compose_audio(parent: &AudioProps, a: &mut AudioProps) -> bool {
    let db = parent.volume_db.base;
    map(&mut a.volume_db, |v| v + db);
    a.muted |= parent.muted;
    !parent.volume_db.is_animated()
        && !parent.pan.is_animated()
        && parent.pan.base == 0.0
        && parent.fade_in == Time::ZERO
        && parent.fade_out == Time::ZERO
        && parent.voice_fx.is_none()
        && parent.denoise.is_none()
        && parent.normalize.is_none()
}

/// Puts the clips of a compound back on the timeline, looking the same.
pub(super) fn explode_compound(p: &mut Project, id: ClipId, cx: &mut Ctx) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = p.timeline.tracks[ti].clips[ci].clone();
    let ClipKind::Compound(cc) = &c.kind else {
        return Err(EditError::Invalid("not a compound clip".into()));
    };
    p.timeline.tracks[ti].clips.remove(ci);
    let (home, was_main) = (p.timeline.tracks[ti].id, p.timeline.tracks[ti].is_main);
    let window = TimeRange::new(cc.source_in, c.duration.scale_f64(cc.rate));
    let rate = cc.rate;
    let canvas = p.settings.canvas;
    let half = Vec2::new(canvas.width as f32 / 2.0, canvas.height as f32 / 2.0);
    let fr = frame(p);
    let mut links: HashMap<ClipLinkId, ClipLinkId> = HashMap::new();
    let mut whole = cc.effects.is_empty()
        && cc.filter.is_none()
        && cc.adjustment.is_identity()
        && cc.mask.is_none()
        && cc.animation == Default::default();
    for nt in &cc.timeline.tracks {
        let mut clips: Vec<Clip> = Vec::new();
        for x in nt.clips.iter().filter(|x| x.range().intersects(&window)) {
            let mut x = x.clone();
            // Slivers left by the compound's own trim are not worth a clip.
            if x.end() - window.start < fr || window.end() - x.start < fr {
                continue;
            }
            if x.start < window.start {
                trim_start_raw(&mut x, window.start);
            }
            if x.end() > window.end() {
                trim_end_raw(&mut x, window.end());
                x.transition_out = None;
            }
            x.id = ClipId::new();
            x.link = x.link.map(|l| *links.entry(l).or_default());
            x.start = c.start + (x.start - window.start).scale_f64(1.0 / rate);
            if rate != 1.0 {
                x.duration = x.duration.scale_f64(1.0 / rate).max(Time(1));
                x.scale_keyframes(1.0 / rate);
                match &mut x.kind {
                    ClipKind::Media(m) => m.speed = m.speed.scaled(rate),
                    ClipKind::Compound(k) => k.rate *= rate,
                    _ => {}
                }
            }
            x.enabled &= c.enabled && !nt.hidden;
            whole &= x.visual_mut().is_none_or(|v| compose(&cc.visual, half, v));
            if let Some(a) = x.audio_mut() {
                a.muted |= nt.muted;
                whole &= compose_audio(&cc.audio, a);
            }
            clips.push(x);
        }
        let Some(first) = clips.first() else { continue };
        let first = first.start;
        let near = p.timeline.track_index(home);
        if nt.is_main
            && was_main
            && let Some(ti) = near
        {
            // Partners keep their distance to where these clips were.
            cx.before.starts.extend(clips.iter().map(|x| (x.id, x.start)));
            if is_main_magnet(p, ti) {
                ripple_insert(&mut p.timeline.tracks[ti], first, clips);
            } else {
                place_or_relocate(p, ti, clips);
            }
        } else {
            let kind = if nt.is_main { TrackKind::Video } else { nt.kind };
            let dest = free_track(p, kind, span(&clips), near, &[]);
            let track = &mut p.timeline.tracks[dest];
            track.clips.extend(clips);
            track.sort();
        }
    }
    if !whole {
        cx.notice("Some settings of the compound clip could not be passed on to its clips");
    }
    Ok(())
}

/// Shows other media in the same place. Linked sound of the old file changes
/// with it.
pub(super) fn replace_media(p: &mut Project, id: ClipId, media: cl_core::MediaId) -> Result<(), EditError> {
    let asset = p.media.get(&media).ok_or_else(|| not_found("media", media))?.clone();
    let fr = frame(p);
    let (ti, ci) = locate_unlocked(p, id)?;
    let c = &p.timeline.tracks[ti].clips[ci];
    let old = c.media().ok_or_else(|| EditError::Invalid("only media clips can be replaced".into()))?;
    let sound = p.timeline.tracks[ti].kind == TrackKind::Audio;
    if if sound { !asset.info.has_audio && asset.kind != MediaKind::Audio } else { !asset.kind.is_visual() } {
        return Err(EditError::Invalid("that file cannot be used on this track".into()));
    }
    let old = old.media;
    if old == media {
        return Err(EditError::NoOp);
    }
    for m in members(p, id, false) {
        let Some((ti, ci)) = p.timeline.locate(m) else { continue };
        let sound = p.timeline.tracks[ti].kind == TrackKind::Audio;
        let locked = p.timeline.tracks[ti].locked;
        let c = &mut p.timeline.tracks[ti].clips[ci];
        if m != id && (locked || !asset.info.has_audio || !sound || c.media().is_none_or(|m| m.media != old)) {
            c.link = None;
            continue;
        }
        let dur = c.duration;
        let Some(k) = c.media_mut() else { continue };
        k.media = media;
        k.audio_only = sound && asset.kind != MediaKind::Audio;
        k.multicam = None;
        k.stabilize = None;
        k.audio.beats.clear();
        k.audio.measured_lufs = None;
        if asset.is_time_limited() {
            let total = asset.info.duration;
            k.freeze = k.freeze.map(|f| f.clamp_to(Time::ZERO, (total - fr).max(Time::ZERO)));
            let need = k.source_duration(dur);
            k.source_in = k.source_in.min(total - need).max(Time::ZERO);
            if need > total {
                c.duration = Time((total.0 as f64 / k.speed.mean_rate().max(1e-6)) as i64).max(fr);
            }
        } else {
            k.source_in = Time::ZERO;
            k.freeze = None;
        }
        c.name.clone_from(&asset.name);
        clamp_fades(c);
    }
    Ok(())
}

/// Animations that fit into `d`.
fn clamp_animations(c: &mut Clip) {
    let d = c.duration;
    if let Some(a) = c.animations_mut() {
        for x in [&mut a.in_, &mut a.out, &mut a.combo, &mut a.loop_].into_iter().flatten() {
            x.duration = x.duration.min(d);
        }
        if let (Some(i), Some(o)) = (&a.in_, &mut a.out) {
            o.duration = o.duration.min(d - i.duration);
            if o.duration <= Time::ZERO {
                a.out = None;
            }
        }
    }
}

type Shared<'a> = (
    Option<&'a mut Vec<EffectInstance>>,
    Option<&'a mut Option<Mask>>,
    Option<(&'a mut ColorAdjust, &'a mut Option<FilterInstance>)>,
);

fn shared(k: &mut ClipKind) -> Shared<'_> {
    match k {
        ClipKind::Media(m) => (Some(&mut m.effects), Some(&mut m.mask), Some((&mut m.adjustment, &mut m.filter))),
        ClipKind::Compound(c) => (Some(&mut c.effects), Some(&mut c.mask), Some((&mut c.adjustment, &mut c.filter))),
        ClipKind::Text(t) => (Some(&mut t.effects), None, None),
        ClipKind::Sticker(s) => (Some(&mut s.effects), None, None),
        ClipKind::Shape(s) => (Some(&mut s.effects), Some(&mut s.mask), None),
        ClipKind::Adjustment(a) => (Some(&mut a.effects), Some(&mut a.mask), None),
        ClipKind::Caption(_) | ClipKind::Effect(_) | ClipKind::Filter(_) => (None, None, None),
    }
}

pub(super) fn paste_attributes(p: &mut Project, id: ClipId, src: &Clip, mask: AttrMask) -> Result<(), EditError> {
    if src.id == id {
        return Ok(());
    }
    let c = clip_mut(p, id)?;
    if let (Some(sv), Some(tv)) = (src.visual(), c.visual_mut()) {
        if mask.transform {
            let own = std::mem::take(tv);
            *tv = VisualProps {
                opacity: own.opacity,
                blend_mode: own.blend_mode,
                matte: own.matte,
                canvas_fill: own.canvas_fill,
                ..sv.clone()
            };
        }
        if mask.blend {
            tv.opacity = sv.opacity.clone();
            tv.blend_mode = sv.blend_mode;
        }
    }
    if mask.audio
        && let (Some(sa), Some(ta)) = (src.audio(), c.audio_mut())
    {
        let own = std::mem::take(ta);
        *ta = AudioProps { muted: own.muted, beats: own.beats, measured_lufs: own.measured_lufs, ..sa.clone() };
    }
    let mut from = src.clone();
    if mask.animation
        && let (Some(sa), Some(ta)) = (from.animations_mut(), c.animations_mut())
    {
        *ta = sa.clone();
    }
    let mut speed = None;
    // What several kinds of clips have in common.
    {
        let (fx, masks, look) = shared(&mut from.kind);
        let (tfx, tmasks, tlook) = shared(&mut c.kind);
        if mask.effects
            && let (Some(s), Some(t)) = (fx, tfx)
        {
            t.clone_from(s);
        }
        if mask.mask
            && let (Some(s), Some(t)) = (masks, tmasks)
        {
            t.clone_from(s);
        }
        if let (Some((sa, sf)), Some((ta, tf))) = (look, tlook) {
            if mask.adjustment {
                ta.clone_from(sa);
            }
            if mask.filter {
                tf.clone_from(sf);
            }
        }
    }
    match (&src.kind, &mut c.kind) {
        (ClipKind::Media(s), ClipKind::Media(t)) => {
            if mask.mask {
                t.more_masks.clone_from(&s.more_masks);
                t.chroma_key = s.chroma_key;
            }
            if mask.speed && t.freeze.is_none() && s.speed != t.speed {
                speed = Some(s.speed.clone());
            }
        }
        (ClipKind::Text(s), ClipKind::Text(t)) => {
            if mask.text_style {
                t.style = s.style.clone();
                t.bubble.clone_from(&s.bubble);
                t.bubble_style = s.bubble_style;
            }
        }
        (ClipKind::Caption(s), ClipKind::Caption(t)) => {
            if mask.animation {
                t.highlight = s.highlight;
            }
            if mask.text_style {
                t.style = s.style.clone();
            }
        }
        // Titles and captions share how letters look, not how lines are laid out.
        (ClipKind::Text(s), ClipKind::Caption(t)) if mask.text_style => t.style = s.style.clone(),
        (ClipKind::Caption(s), ClipKind::Text(t)) if mask.text_style => t.style = s.style.clone(),
        (ClipKind::Adjustment(s), ClipKind::Adjustment(t)) if mask.adjustment => {
            t.adjustment = s.adjustment.clone();
        }
        (ClipKind::Filter(s), ClipKind::Filter(t)) if mask.filter => t.clone_from(s),
        (ClipKind::Effect(s), ClipKind::Effect(t)) if mask.effects => t.clone_from(s),
        _ => {}
    }
    // Keyframes beyond the end could never be reached.
    if src.duration > c.duration && c.has_keyframes() {
        let d = c.duration;
        c.crop_keyframes(Time::ZERO, d);
    }
    clamp_fades(c);
    clamp_animations(c);
    if let Some(s) = speed {
        for m in super::trim::free_members(p, id, false)? {
            set_speed(p, m, &s)?;
        }
    }
    Ok(())
}
