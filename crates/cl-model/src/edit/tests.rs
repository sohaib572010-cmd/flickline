use super::*;
use crate::command::KfValue;
use crate::project::EditFlags;
use crate::project::{MediaAsset, ProbeInfo};
use crate::props::Transition;
use crate::timeline::TextClip;
use crate::undo::Editor;
use cl_core::{MediaId, Time};

fn video(secs: i64) -> MediaAsset {
    MediaAsset {
        id: MediaId::new(),
        name: format!("v{secs}"),
        path: "/tmp/v.mp4".into(),
        rel_path: None,
        kind: MediaKind::Video,
        info: ProbeInfo {
            duration: Time::from_secs(secs),
            width: 1920,
            height: 1080,
            has_video: true,
            has_audio: true,
            ..Default::default()
        },
        content_hash: "h".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
    }
}

fn setup(n: usize) -> (Project, MediaAsset, Vec<ClipId>) {
    let mut p = crate::new_project("t");
    let a = video(10);
    apply(&mut p, &Command::ImportMedia { assets: vec![a.clone()] }).unwrap();
    let clips: Vec<Clip> = (0..n).map(|_| Clip::from_media(&a, Time::ZERO)).collect();
    let ids = clips.iter().map(|c| c.id).collect();
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips }).unwrap();
    (p, a, ids)
}

fn main_clips(p: &Project) -> &Vec<Clip> {
    &p.timeline.tracks[p.timeline.main_index().unwrap()].clips
}

fn s(x: i64) -> Time {
    Time::from_secs(x)
}

#[test]
fn insert_sequential_and_magnet_insert_at_cut() {
    let (mut p, a, ids) = setup(2);
    assert_eq!(main_clips(&p)[1].start, s(10));
    // Insert at 12s: nearest cut is 10s -> goes between the two clips.
    let c = Clip::from_media(&a, Time::ZERO);
    let cid = c.id;
    apply(&mut p, &Command::InsertClips { at: s(12), track: TrackTarget::Main, clips: vec![c] }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.iter().map(|c| c.id).collect::<Vec<_>>(), vec![ids[0], cid, ids[1]]);
    assert_eq!(m[2].start, s(20));
}

#[test]
fn split_then_undo_restores() {
    let (mut p, _, ids) = setup(1);
    let orig = p.clone();
    let r = apply(&mut p, &Command::Split { time: s(4), scope: SplitScope::Clips { ids: vec![ids[0]] } }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0].duration, s(4));
    assert_eq!(m[1].start, s(4));
    assert_eq!(m[1].media().unwrap().source_in, s(4));
    crate::patch::apply_patch(&mut p, &r.backward);
    assert_eq!(p, orig);
}

#[test]
fn split_reversed_clip_keeps_source_continuity() {
    let (mut p, _, ids) = setup(1);
    apply(&mut p, &Command::Reverse { ids: vec![ids[0]] }).unwrap();
    apply(&mut p, &Command::Split { time: s(3), scope: SplitScope::Main }).unwrap();
    let m = main_clips(&p);
    let (l, r) = (&m[0], &m[1]);
    // Left plays source 10s..7s, right plays 7s..0s.
    assert_eq!(l.media().unwrap().source_time_at(Time::ZERO, l.duration), s(10));
    assert_eq!(l.media().unwrap().source_in, s(7));
    assert_eq!(r.media().unwrap().source_time_at(Time::ZERO, r.duration), s(7));
}

#[test]
fn delete_ripples_main_with_magnet() {
    let (mut p, _, ids) = setup(3);
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.len(), 2);
    assert_eq!(m[1].start, s(10));
}

#[test]
fn magnet_off_leaves_gap() {
    let (mut p, _, ids) = setup(3);
    apply(&mut p, &Command::SetEditFlags { flags: EditFlags { magnet: false, linkage: true } }).unwrap();
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false }).unwrap();
    assert_eq!(main_clips(&p)[1].start, s(20));
}

#[test]
fn trim_limits_to_media_handles() {
    let (mut p, _, ids) = setup(1);
    // Can't extend beyond source length.
    let r = apply(&mut p, &Command::TrimClip { id: ids[0], edge: Edge::End, new_time: s(30), ripple: false });
    assert!(matches!(r, Err(EditError::NoOp)));
    apply(&mut p, &Command::TrimClip { id: ids[0], edge: Edge::Start, new_time: s(2), ripple: false }).unwrap();
    let c = &main_clips(&p)[0];
    // Magnet pulls it back to 0; source_in advanced.
    assert_eq!(c.start, Time::ZERO);
    assert_eq!(c.duration, s(8));
    assert_eq!(c.media().unwrap().source_in, s(2));
    // Extend start back by 5s: only 2s of handle available.
    apply(&mut p, &Command::TrimClip { id: ids[0], edge: Edge::Start, new_time: s(-5), ripple: false }).unwrap();
    assert_eq!(main_clips(&p)[0].duration, s(10));
}

#[test]
fn linkage_overlay_follows_main_clip() {
    let (mut p, _, ids) = setup(2);
    let txt = Clip::new("t", s(12), s(2), ClipKind::Text(TextClip::new("hi")));
    let tid = txt.id;
    apply(&mut p, &Command::InsertClips { at: s(12), track: TrackTarget::Auto, clips: vec![txt] }).unwrap();
    assert_eq!(p.timeline.clip(tid).unwrap().attached_to, Some(ids[1]));
    // Deleting the first main clip ripples clip 2 to 0; text follows to 2s.
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[0]], ripple: false }).unwrap();
    assert_eq!(p.timeline.clip(tid).unwrap().start, s(2));
}

#[test]
fn overlay_drop_on_occupied_picks_new_track() {
    let (mut p, a, _) = setup(1);
    let c1 = Clip::from_media(&a, Time::ZERO);
    let c2 = Clip::from_media(&a, Time::ZERO);
    apply(&mut p, &Command::InsertClips { at: s(1), track: TrackTarget::Auto, clips: vec![c1] }).unwrap();
    apply(&mut p, &Command::InsertClips { at: s(2), track: TrackTarget::Auto, clips: vec![c2] }).unwrap();
    let video_tracks = p.timeline.tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
    assert_eq!(video_tracks, 3);
    // Overlays sit above main.
    assert_eq!(p.timeline.main_index().unwrap(), 2);
}

#[test]
fn move_reorders_main_track() {
    let (mut p, _, ids) = setup(3);
    // Drag first clip to ~25s: lands after the (compacted) last clip.
    apply(&mut p, &Command::MoveClips { ids: vec![ids[0]], delta: s(25), track: None }).unwrap();
    let order: Vec<ClipId> = main_clips(&p).iter().map(|c| c.id).collect();
    assert_eq!(order, vec![ids[1], ids[2], ids[0]]);
}

#[test]
fn move_main_clip_to_overlay() {
    let (mut p, _, ids) = setup(2);
    let main_id = p.timeline.tracks[p.timeline.main_index().unwrap()].id;
    apply(
        &mut p,
        &Command::MoveClips {
            ids: vec![ids[1]],
            delta: Time::ZERO,
            track: Some(TrackTarget::NewAbove { id: main_id }),
        },
    )
    .unwrap();
    assert_eq!(main_clips(&p).len(), 1);
    let (ti, _) = p.timeline.locate(ids[1]).unwrap();
    assert!(!p.timeline.tracks[ti].is_main);
    assert_eq!(p.timeline.clip(ids[1]).unwrap().start, s(10));
}

#[test]
fn locked_track_rejects() {
    let (mut p, _, ids) = setup(1);
    let main_id = p.timeline.tracks[p.timeline.main_index().unwrap()].id;
    apply(
        &mut p,
        &Command::SetTrackFlags { id: main_id, flags: TrackFlags { locked: Some(true), ..Default::default() } },
    )
    .unwrap();
    let before = p.clone();
    assert_eq!(
        apply(&mut p, &Command::DeleteClips { ids: vec![ids[0]], ripple: false }).unwrap_err(),
        EditError::Locked
    );
    assert_eq!(p, before);
}

#[test]
fn speed_changes_duration_and_ripples() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::SetSpeed { id: ids[0], speed: Speed::constant(2.0) }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m[0].duration, s(5));
    assert_eq!(m[1].start, s(5));
}

#[test]
fn transitions_clamped_and_removed_when_not_adjacent() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::SetTransition { clip: ids[0], transition: Some(Transition::new("mix", s(60))) }).unwrap();
    assert_eq!(main_clips(&p)[0].transition_out.as_ref().unwrap().duration, s(10));
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false }).unwrap();
    assert!(main_clips(&p)[0].transition_out.is_none());
}

#[test]
fn separate_audio_links_and_mutes() {
    let (mut p, _, ids) = setup(1);
    apply(&mut p, &Command::SeparateAudio { id: ids[0] }).unwrap();
    let v = p.timeline.clip(ids[0]).unwrap();
    assert!(v.media().unwrap().audio.muted);
    let link = v.link.unwrap();
    let audio = p.timeline.clips().find(|c| c.link == Some(link) && c.id != ids[0]).unwrap();
    let (ti, _) = p.timeline.locate(audio.id).unwrap();
    assert_eq!(p.timeline.tracks[ti].kind, TrackKind::Audio);
    // Linked clips move together.
    let aid = audio.id;
    apply(&mut p, &Command::SetEditFlags { flags: EditFlags { magnet: false, linkage: true } }).unwrap();
    apply(&mut p, &Command::MoveClips { ids: vec![ids[0]], delta: s(3), track: None }).unwrap();
    assert_eq!(p.timeline.clip(aid).unwrap().start, s(3));
}

#[test]
fn freeze_inserts_still() {
    let (mut p, _, ids) = setup(1);
    apply(&mut p, &Command::Freeze { clip: ids[0], at: s(4), duration: s(3) }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.len(), 3);
    assert_eq!(m[1].media().unwrap().freeze, Some(s(4)));
    assert_eq!(m[2].start, s(7));
    assert_eq!(p.duration(), s(13));
}

#[test]
fn compound_roundtrip() {
    let (mut p, _, ids) = setup(3);
    apply(&mut p, &Command::CreateCompound { ids: vec![ids[0], ids[1]] }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.len(), 2);
    let cid = m[0].id;
    assert!(matches!(m[0].kind, ClipKind::Compound(_)));
    assert_eq!(m[0].duration, s(20));
    apply(&mut p, &Command::ExplodeCompound { id: cid }).unwrap();
    assert_eq!(main_clips(&p).len(), 3);
    assert_eq!(p.duration(), s(30));
}

#[test]
fn set_props_and_keyframes() {
    let (mut p, _, ids) = setup(1);
    apply(
        &mut p,
        &Command::SetClipProps {
            id: ids[0],
            patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": 0.5}}}}),
        },
    )
    .unwrap();
    assert_eq!(main_clips(&p)[0].visual().unwrap().opacity.base, 0.5);
    let bad = apply(&mut p, &Command::SetClipProps { id: ids[0], patch: serde_json::json!({"start": 5}) });
    assert!(bad.is_err());
    apply(
        &mut p,
        &Command::SetKeyframe {
            clip: ids[0],
            path: "kind.visual.opacity".into(),
            t: s(1),
            value: KfValue::Scalar(0.2),
            interp: None,
        },
    )
    .unwrap();
    apply(
        &mut p,
        &Command::SetKeyframe {
            clip: ids[0],
            path: "kind.visual.opacity".into(),
            t: s(3),
            value: KfValue::Scalar(1.0),
            interp: None,
        },
    )
    .unwrap();
    let o = &main_clips(&p)[0].visual().unwrap().opacity;
    assert!((o.eval(s(2)) - 0.6).abs() < 1e-4);
    // Keyframes survive a split, continuous at the cut.
    apply(&mut p, &Command::Split { time: s(2), scope: SplitScope::Main }).unwrap();
    let r = &main_clips(&p)[1];
    assert!((r.visual().unwrap().opacity.eval(Time::ZERO) - 0.6).abs() < 1e-4);
}

#[test]
fn editor_transactions_coalesce() {
    let (p, _, ids) = setup(1);
    let mut ed = Editor::new(p.clone());
    ed.begin_transaction("Opacity").unwrap();
    for i in 1..=10 {
        let v = 1.0 - i as f32 * 0.05;
        ed.apply(&Command::SetClipProps {
            id: ids[0],
            patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": v}}}}),
        })
        .unwrap();
    }
    ed.commit_transaction().unwrap();
    assert_eq!(ed.undo_stack().len(), 1);
    assert_eq!(ed.undo_stack().undo_label(), Some("Opacity"));
    ed.undo().unwrap();
    assert_eq!(ed.project(), &p);
    ed.redo().unwrap();
    assert!((main_clips(ed.project())[0].visual().unwrap().opacity.base - 0.5).abs() < 1e-5);
    // Rollback restores exactly.
    ed.begin_transaction("x").unwrap();
    ed.apply(&Command::DeleteClips { ids: vec![ids[0]], ripple: true }).unwrap();
    let r = ed.rollback_transaction().unwrap();
    assert_ne!(r.changes.len(), 0);
    assert_eq!(main_clips(ed.project()).len(), 1);
}

#[test]
fn delete_left_right() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::DeleteLeft { time: s(3), ids: vec![ids[0]] }).unwrap();
    assert_eq!(main_clips(&p)[0].duration, s(7));
    assert_eq!(main_clips(&p)[1].start, s(7));
    apply(&mut p, &Command::DeleteRight { time: s(9), ids: vec![] }).unwrap();
    assert_eq!(main_clips(&p)[1].duration, s(2));
}

#[test]
fn entity_changes_cover_moves_between_tracks() {
    let (mut p, _, ids) = setup(2);
    let main_id = p.timeline.tracks[p.timeline.main_index().unwrap()].id;
    let r = apply(
        &mut p,
        &Command::MoveClips {
            ids: vec![ids[1]],
            delta: Time::ZERO,
            track: Some(TrackTarget::NewAbove { id: main_id }),
        },
    )
    .unwrap();
    let upserts =
        r.changes.iter().filter(|c| matches!(c, EntityChange::ClipUpsert { clip, .. } if clip.id == ids[1])).count();
    assert_eq!(upserts, 1);
    let first_upsert = r.changes.iter().position(|c| matches!(c, EntityChange::ClipUpsert { .. })).unwrap();
    let last_remove = r.changes.iter().rposition(|c| matches!(c, EntityChange::ClipRemove { .. })).unwrap_or(0);
    assert!(last_remove < first_upsert);
}

fn multicam_setup() -> (Project, MediaAsset, MediaAsset, MulticamGroup) {
    let mut p = crate::new_project("mc");
    let (a, b) = (video(10), video(8));
    apply(&mut p, &Command::ImportMedia { assets: vec![a.clone(), b.clone()] }).unwrap();
    // Angle B started recording 2 s after angle A.
    let g = MulticamGroup {
        id: cl_core::MulticamId::new(),
        name: "Interview".into(),
        angles: vec![
            crate::timeline::MulticamAngle { media: a.id, name: "Wide".into(), offset: s(0) },
            crate::timeline::MulticamAngle { media: b.id, name: "Close".into(), offset: s(2) },
        ],
    };
    (p, a, b, g)
}

#[test]
fn create_multicam_spans_all_angles_with_master_audio() {
    let (mut p, a, _b, g) = multicam_setup();
    apply(
        &mut p,
        &Command::CreateMulticam {
            group: g.clone(),
            at: s(0),
            track: TrackTarget::Main,
            audio_angle: Some(0),
            replace: vec![],
        },
    )
    .unwrap();
    assert_eq!(p.timeline.multicam, vec![g.clone()]);
    let seg = &main_clips(&p)[0];
    assert_eq!(seg.duration, s(10), "span = max(10, 2 + 8)");
    let m = seg.media().unwrap();
    assert_eq!((m.media, m.source_in, m.multicam.map(|r| r.angle)), (a.id, s(0), Some(0)));
    assert!(m.audio.muted, "program audio comes from the master clip");
    let audio: Vec<&Clip> = p.timeline.clips().filter(|c| c.media().is_some_and(|m| m.audio_only)).collect();
    assert_eq!(audio.len(), 1);
    assert_eq!((audio[0].start, audio[0].duration), (s(0), s(10)));
    // Fewer than two angles is rejected.
    let mut one = g.clone();
    one.id = cl_core::MulticamId::new();
    one.angles.truncate(1);
    assert!(
        apply(
            &mut p,
            &Command::CreateMulticam {
                group: one,
                at: s(0),
                track: TrackTarget::Auto,
                audio_angle: None,
                replace: vec![]
            }
        )
        .is_err()
    );
}

#[test]
fn switch_angle_cuts_and_keeps_sync() {
    let (p, _a, b, g) = multicam_setup();
    let mut ed = Editor::new(p);
    ed.apply(&Command::CreateMulticam {
        group: g,
        at: s(0),
        track: TrackTarget::Main,
        audio_angle: None,
        replace: vec![],
    })
    .unwrap();
    let seg = main_clips(ed.project())[0].id;
    // Angle B has no footage before group time 2 s.
    assert!(ed.apply(&Command::SwitchAngle { clip: seg, angle: 1, at: Some(s(1)) }).is_err());
    ed.apply(&Command::SwitchAngle { clip: seg, angle: 1, at: Some(s(4)) }).unwrap();
    let m = main_clips(ed.project());
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].start, m[0].duration, m[0].media().unwrap().multicam.unwrap().angle), (s(0), s(4), 0));
    let right = m[1].media().unwrap();
    assert_eq!((m[1].start, right.media, right.multicam.unwrap().angle), (s(4), b.id, 1));
    // Group time 4 s on angle B (offset 2 s) is source time 2 s.
    assert_eq!(right.source_in, s(2));
    assert_eq!(m[1].name, "Close");
    // Switching back at the clip start does not cut again.
    let right_id = m[1].id;
    ed.apply(&Command::SwitchAngle { clip: right_id, angle: 0, at: Some(s(4)) }).unwrap();
    let m = main_clips(ed.project());
    assert_eq!(m.len(), 2);
    assert_eq!(m[1].media().unwrap().source_in, s(4));
    // Undo restores the cut; undo again removes the multicam entirely.
    ed.undo().unwrap();
    ed.undo().unwrap();
    assert_eq!(main_clips(ed.project()).len(), 1);
    ed.undo().unwrap();
    assert_eq!(ed.project().timeline.multicam.len(), 0);
}

#[test]
fn multiview_shows_all_angles_in_sync() {
    let (mut p, a, b, g) = multicam_setup();
    apply(
        &mut p,
        &Command::CreateMulticam {
            group: g,
            at: s(5),
            track: TrackTarget::Main,
            audio_angle: Some(0),
            replace: vec![],
        },
    )
    .unwrap();
    let mv = crate::multicam::multiview(&p);
    assert_eq!(mv.timeline.tracks.len(), 2, "one track per angle, nothing else");
    let wide = &mv.timeline.tracks[0].clips[0];
    let close = &mv.timeline.tracks[1].clips[0];
    // The main-track magnet places the segment at 0 s (no leading gap) and the
    // master audio follows it.
    assert_eq!((wide.media().unwrap().media, wide.start, wide.duration), (a.id, s(0), s(10)));
    let audio = p.timeline.clips().find(|c| c.media().is_some_and(|m| m.audio_only)).unwrap();
    assert_eq!(audio.start, s(0));
    // Angle B has footage from group time 2 s: placed 2 s into the segment.
    assert_eq!((close.media().unwrap().media, close.start, close.duration), (b.id, s(2), s(8)));
    assert_eq!(close.media().unwrap().source_in, s(0));
    // Left/right halves of the canvas, all muted.
    let pos = |c: &Clip| c.visual().unwrap().position.eval(Time::ZERO).x;
    assert!(pos(wide) < 0.0 && pos(close) > 0.0);
    assert!(mv.timeline.clips().all(|c| c.media().unwrap().audio.muted));
}
