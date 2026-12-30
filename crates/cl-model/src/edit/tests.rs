use super::*;
use crate::command::{AttrMask, Edge, KfValue, MediaPatch, PasteLane, SplitScope, TrackAudio};
use crate::project::EditFlags;
use crate::project::{MediaAsset, ProbeInfo};
use crate::props::Transition;
use crate::speed::Speed;
use crate::timeline::TextClip;
use crate::undo::Editor;
use crate::{SpanStyle, TextSpan, new_project};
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
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    }
}

fn setup(n: usize) -> (Project, MediaAsset, Vec<ClipId>) {
    let mut p = crate::new_project("t");
    let a = video(10);
    apply(&mut p, &Command::ImportMedia { assets: vec![a.clone()] }).unwrap();
    let clips: Vec<Clip> = (0..n).map(|_| Clip::from_media(&a, Time::ZERO)).collect();
    let ids = clips.iter().map(|c| c.id).collect();
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips, mode: Default::default() })
        .unwrap();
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
    apply(
        &mut p,
        &Command::InsertClips { at: s(12), track: TrackTarget::Main, clips: vec![c], mode: Default::default() },
    )
    .unwrap();
    let m = main_clips(&p);
    assert_eq!(m.iter().map(|c| c.id).collect::<Vec<_>>(), vec![ids[0], cid, ids[1]]);
    assert_eq!(m[2].start, s(20));
}

#[test]
fn split_then_undo_restores() {
    let (mut p, _, ids) = setup(1);
    let orig = p.clone();
    let r =
        apply(&mut p, &Command::Split { time: s(4), scope: SplitScope::Clips { ids: vec![ids[0]] }, unlinked: false })
            .unwrap();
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
    apply(&mut p, &Command::Reverse { ids: vec![ids[0]], unlinked: false }).unwrap();
    apply(&mut p, &Command::Split { time: s(3), scope: SplitScope::Main, unlinked: false }).unwrap();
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
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false, unlinked: false }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m.len(), 2);
    assert_eq!(m[1].start, s(10));
}

#[test]
fn magnet_off_leaves_gap() {
    let (mut p, _, ids) = setup(3);
    apply(&mut p, &Command::SetEditFlags { flags: EditFlags { magnet: false, linkage: true, ripple_all: false } })
        .unwrap();
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false, unlinked: false }).unwrap();
    assert_eq!(main_clips(&p)[1].start, s(20));
}

#[test]
fn trim_limits_to_media_handles() {
    let (mut p, _, ids) = setup(1);
    // Can't extend beyond source length.
    let r = apply(
        &mut p,
        &Command::TrimClip { id: ids[0], edge: Edge::End, new_time: s(30), ripple: false, unlinked: false },
    );
    assert!(matches!(r, Err(EditError::NoOp)));
    apply(&mut p, &Command::TrimClip { id: ids[0], edge: Edge::Start, new_time: s(2), ripple: false, unlinked: false })
        .unwrap();
    let c = &main_clips(&p)[0];
    // Magnet pulls it back to 0; source_in advanced.
    assert_eq!(c.start, Time::ZERO);
    assert_eq!(c.duration, s(8));
    assert_eq!(c.media().unwrap().source_in, s(2));
    // Extend start back by 5s: only 2s of handle available.
    apply(
        &mut p,
        &Command::TrimClip { id: ids[0], edge: Edge::Start, new_time: s(-5), ripple: false, unlinked: false },
    )
    .unwrap();
    assert_eq!(main_clips(&p)[0].duration, s(10));
}

#[test]
fn linkage_overlay_follows_main_clip() {
    let (mut p, _, ids) = setup(2);
    let txt = Clip::new("t", s(12), s(2), ClipKind::Text(TextClip::new("hi")));
    let tid = txt.id;
    apply(
        &mut p,
        &Command::InsertClips { at: s(12), track: TrackTarget::Auto, clips: vec![txt], mode: Default::default() },
    )
    .unwrap();
    assert_eq!(p.timeline.clip(tid).unwrap().attached_to, Some(ids[1]));
    // Deleting the first main clip ripples clip 2 to 0; text follows to 2s.
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[0]], ripple: false, unlinked: false }).unwrap();
    assert_eq!(p.timeline.clip(tid).unwrap().start, s(2));
}

#[test]
fn overlay_drop_on_occupied_picks_new_track() {
    let (mut p, a, _) = setup(1);
    let c1 = Clip::from_media(&a, Time::ZERO);
    let c2 = Clip::from_media(&a, Time::ZERO);
    apply(
        &mut p,
        &Command::InsertClips { at: s(1), track: TrackTarget::Auto, clips: vec![c1], mode: Default::default() },
    )
    .unwrap();
    apply(
        &mut p,
        &Command::InsertClips { at: s(2), track: TrackTarget::Auto, clips: vec![c2], mode: Default::default() },
    )
    .unwrap();
    let video_tracks = p.timeline.tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
    assert_eq!(video_tracks, 3);
    // Overlays sit above main.
    assert_eq!(p.timeline.main_index().unwrap(), 2);
}

#[test]
fn move_reorders_main_track() {
    let (mut p, _, ids) = setup(3);
    // Drag first clip to ~25s: lands after the (compacted) last clip.
    apply(
        &mut p,
        &Command::MoveClips { ids: vec![ids[0]], delta: s(25), track: None, mode: Default::default(), unlinked: false },
    )
    .unwrap();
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
            mode: Default::default(),
            unlinked: false,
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
        apply(&mut p, &Command::DeleteClips { ids: vec![ids[0]], ripple: false, unlinked: false }).unwrap_err(),
        EditError::Locked
    );
    assert_eq!(p, before);
}

#[test]
fn speed_changes_duration_and_ripples() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::SetSpeed { id: ids[0], speed: Speed::constant(2.0), unlinked: false }).unwrap();
    let m = main_clips(&p);
    assert_eq!(m[0].duration, s(5));
    assert_eq!(m[1].start, s(5));
}

#[test]
fn transitions_clamped_and_removed_when_not_adjacent() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::SetTransition { clip: ids[0], transition: Some(Transition::new("mix", s(60))) }).unwrap();
    assert_eq!(main_clips(&p)[0].transition_out.as_ref().unwrap().duration, s(10));
    apply(&mut p, &Command::DeleteClips { ids: vec![ids[1]], ripple: false, unlinked: false }).unwrap();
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
    apply(&mut p, &Command::SetEditFlags { flags: EditFlags { magnet: false, linkage: true, ripple_all: false } })
        .unwrap();
    apply(
        &mut p,
        &Command::MoveClips { ids: vec![ids[0]], delta: s(3), track: None, mode: Default::default(), unlinked: false },
    )
    .unwrap();
    assert_eq!(p.timeline.clip(aid).unwrap().start, s(3));
}

#[test]
fn freeze_inserts_still() {
    let (mut p, _, ids) = setup(1);
    apply(&mut p, &Command::Freeze { clip: ids[0], at: s(4), duration: s(3), unlinked: false }).unwrap();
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
    apply(&mut p, &Command::Split { time: s(2), scope: SplitScope::Main, unlinked: false }).unwrap();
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
    ed.apply(&Command::DeleteClips { ids: vec![ids[0]], ripple: true, unlinked: false }).unwrap();
    let r = ed.rollback_transaction().unwrap();
    assert_ne!(r.changes.len(), 0);
    assert_eq!(main_clips(ed.project()).len(), 1);
}

#[test]
fn delete_left_right() {
    let (mut p, _, ids) = setup(2);
    apply(&mut p, &Command::DeleteLeft { time: s(3), ids: vec![ids[0]], unlinked: false }).unwrap();
    assert_eq!(main_clips(&p)[0].duration, s(7));
    assert_eq!(main_clips(&p)[1].start, s(7));
    apply(&mut p, &Command::DeleteRight { time: s(9), ids: vec![], unlinked: false }).unwrap();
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
            mode: Default::default(),
            unlinked: false,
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

fn canvas(p: &Project, w: u32) -> Command {
    let mut settings = p.settings.clone();
    settings.canvas.width = w;
    Command::SetProjectSettings { settings }
}

#[test]
fn undo_keeps_the_magnet_flag_and_gaps() {
    let (p, _, ids) = setup(3);
    let mut ed = Editor::new(p);
    let flags = |magnet| Command::SetEditFlags { flags: EditFlags { magnet, linkage: true, ripple_all: false } };
    ed.apply(&canvas(ed.project(), 1080)).unwrap();
    let steps = ed.undo_stack().len();
    ed.apply(&flags(false)).unwrap();
    assert_eq!(ed.undo_stack().len(), steps, "a flag is not an undo step");
    ed.undo().unwrap();
    assert!(!ed.project().settings.edit.magnet, "undoing a canvas change keeps the flag");
    // Leave a gap, then turn the magnet on: that closes it and can be undone.
    ed.apply(&Command::DeleteClips { ids: vec![ids[1]], ripple: false, unlinked: false }).unwrap();
    assert_eq!(main_clips(ed.project())[1].start, s(20));
    ed.apply(&flags(true)).unwrap();
    assert_eq!(main_clips(ed.project())[1].start, s(10));
    ed.undo().unwrap();
    assert!(ed.project().settings.edit.magnet);
    assert_eq!(main_clips(ed.project())[1].start, s(20));
    // An edit elsewhere leaves the gap alone; one on the main track closes it.
    let txt = Clip::new("t", s(1), s(2), ClipKind::Text(TextClip::new("hi")));
    ed.apply(&Command::InsertClips { at: s(1), track: TrackTarget::Auto, clips: vec![txt], mode: Default::default() })
        .unwrap();
    assert_eq!(main_clips(ed.project())[1].start, s(20));
    ed.apply(&Command::TrimClip { id: ids[0], edge: Edge::End, new_time: s(6), ripple: false, unlinked: false })
        .unwrap();
    assert_eq!(main_clips(ed.project())[1].start, s(6));
}

#[test]
fn imports_and_proxies_during_a_gesture_survive_its_undo() {
    let (p, a, ids) = setup(1);
    let mut ed = Editor::new(p);
    ed.begin_transaction("Drag").unwrap();
    let fade = |v: f64| Command::SetClipProps {
        id: ids[0],
        patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": v}}}}),
    };
    ed.apply(&fade(0.5)).unwrap();
    let extra = video(3);
    ed.apply(&Command::ImportMedia { assets: vec![extra.clone()] }).unwrap();
    let mut probed = a.clone();
    probed.proxy.path = Some("/tmp/p.cljpg".into());
    ed.apply(&Command::UpdateMedia { asset: probed.clone() }).unwrap();
    ed.apply(&fade(0.2)).unwrap();
    ed.commit_transaction().unwrap();
    ed.undo().unwrap();
    assert_eq!(main_clips(ed.project())[0].visual().unwrap().opacity.base, 1.0);
    assert!(ed.project().media.contains_key(&extra.id));
    assert_eq!(ed.project().media[&a.id], probed);
}

#[test]
fn undo_of_relink_keeps_newer_facts() {
    let (p, a, _) = setup(1);
    let mut ed = Editor::new(p);
    ed.apply(&Command::RelinkMedia { id: a.id, path: a.path.clone(), content_hash: "new".into() }).unwrap();
    let mut probed = ed.project().media[&a.id].clone();
    probed.proxy.path = Some("/tmp/p.cljpg".into());
    ed.apply(&Command::UpdateMedia { asset: probed }).unwrap();
    ed.undo().unwrap();
    let now = &ed.project().media[&a.id];
    assert_eq!(now.content_hash, "h");
    assert_eq!(now.proxy.path.as_deref(), Some("/tmp/p.cljpg"));
}

#[test]
fn a_gesture_without_effect_leaves_no_trace() {
    let (p, _, ids) = setup(1);
    let mut ed = Editor::new(p);
    let rev = ed.rev();
    let still = Command::MoveClips {
        ids: vec![ids[0]],
        delta: Time::ZERO,
        track: None,
        mode: Default::default(),
        unlinked: false,
    };
    let r = ed.commit_gesture("Move".into(), vec![still.clone()]).unwrap();
    assert_eq!((r.rev, r.changes.len(), ed.undo_stack().len()), (rev, 0, 0));
    // Parts of a gesture that change nothing do not spoil the rest.
    let trim = Command::TrimClip { id: ids[0], edge: Edge::End, new_time: s(5), ripple: false, unlinked: false };
    let r = ed.commit_gesture("Trim".into(), vec![still, trim]).unwrap();
    assert_eq!((r.rev, ed.undo_stack().len()), (rev + 1, 1));
    assert_eq!(r.undo_label.as_deref(), Some("Trim"));
}

#[test]
fn text_edits_keep_spans_in_step() {
    let mut p = new_project("t");
    let mut t = TextClip::new("hello big world");
    let bold = SpanStyle { bold: Some(true), ..Default::default() };
    t.spans = vec![TextSpan { start: 6, end: 9, style: bold.clone() }];
    let c = Clip::new("t", Time::ZERO, Time::from_secs(2), ClipKind::Text(t));
    let id = c.id;
    apply(
        &mut p,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
    )
    .unwrap();
    let set = |p: &mut Project, patch: serde_json::Value| {
        apply(p, &Command::SetClipProps { id, patch }).unwrap();
        match &p.timeline.clip(id).unwrap().kind {
            ClipKind::Text(t) => (t.content.clone(), t.spans.clone(), t.style.clone()),
            _ => unreachable!(),
        }
    };
    let (_, s, _) = set(&mut p, serde_json::json!({"kind": {"content": "oh hello big world"}}));
    assert_eq!(s, vec![TextSpan { start: 9, end: 12, style: bold.clone() }]);
    // A patch that brings its own spans is taken as it is (and tidied).
    let own = serde_json::json!({"kind": {"content": "abc", "spans": [
        {"start": 1, "end": 99, "style": {"bold": true}}, {"start": 5, "end": 7, "style": {"italic": true}}],
        "style": {"curve": 900.0}}});
    let (_, s, st) = set(&mut p, own);
    assert_eq!(s, vec![TextSpan { start: 1, end: 3, style: bold }]);
    assert_eq!(st.curve, 100.0);
}

fn caption(text: &str, start: i64, secs: i64, times: &[i64]) -> Clip {
    let mut k = crate::CaptionClip {
        text: text.into(),
        style: crate::timeline::caption_style(),
        visual: crate::timeline::caption_visual(),
        spans: vec![],
        animation: Default::default(),
        highlight: None,
        word_times: times.iter().map(|t| s(*t)).collect(),
    };
    k.spans = vec![TextSpan { start: 4, end: 7, style: SpanStyle { bold: Some(true), ..Default::default() } }];
    Clip::new(text, s(start), s(secs), ClipKind::Caption(k))
}

type CaptionFacts = (String, Time, Time, Vec<Time>, Vec<(u32, u32)>);

fn captions_of(p: &Project) -> Vec<CaptionFacts> {
    let t = p.timeline.tracks.iter().find(|t| t.clips.iter().any(|c| c.text_content().is_some())).unwrap();
    t.clips
        .iter()
        .map(|c| match &c.kind {
            ClipKind::Caption(k) => (
                k.text.clone(),
                c.start,
                c.end(),
                k.word_times.clone(),
                k.spans.iter().map(|s| (s.start, s.end)).collect(),
            ),
            _ => unreachable!(),
        })
        .collect()
}

#[test]
fn captions_split_at_a_letter_and_merge_back() {
    let mut p = new_project("t");
    let c = caption("one two three four", 0, 4, &[0, 1, 2, 3]);
    let id = c.id;
    apply(
        &mut p,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
    )
    .unwrap();
    apply(&mut p, &Command::SplitCaption { id, offset: 8, at: None }).unwrap();
    let got = captions_of(&p);
    assert_eq!(got[0], ("one two".into(), s(0), s(2), vec![s(0), s(1)], vec![(4, 7)]));
    assert_eq!(got[1], ("three four".into(), s(2), s(4), vec![s(0), s(1)], vec![]));
    assert_eq!(p.timeline.clip(id).unwrap().name, "one two");
    let track = p.timeline.tracks.iter().find(|t| t.clips.iter().any(|c| c.id == id)).unwrap();
    let ids: Vec<ClipId> = track.clips.iter().map(|c| c.id).rev().collect();
    apply(&mut p, &Command::MergeCaptions { ids }).unwrap();
    let got = captions_of(&p);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0], ("one two three four".into(), s(0), s(4), vec![s(0), s(1), s(2), s(3)], vec![(4, 7)]));
    // Without word times the text decides; an explicit time wins.
    let c = caption("aaaa bbbb", 10, 2, &[]);
    let id = c.id;
    apply(
        &mut p,
        &Command::InsertClips { at: s(10), track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
    )
    .unwrap();
    apply(&mut p, &Command::SplitCaption { id, offset: 4, at: Some(s(11)) }).unwrap();
    assert_eq!(p.timeline.clip(id).unwrap().end(), s(11));
    assert!(apply(&mut p, &Command::SplitCaption { id, offset: 0, at: None }).is_err());
}

#[test]
fn a_text_clip_is_called_after_its_content_until_renamed() {
    let mut p = new_project("t");
    let c = Clip::new("Default text", Time::ZERO, s(2), ClipKind::Text(TextClip::new("Default text")));
    let id = c.id;
    apply(
        &mut p,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
    )
    .unwrap();
    let set = |p: &mut Project, patch: serde_json::Value| {
        apply(p, &Command::SetClipProps { id, patch }).unwrap();
        p.timeline.clip(id).unwrap().name.clone()
    };
    assert_eq!(set(&mut p, serde_json::json!({"kind": {"content": "Hello\nworld"}})), "Hello");
    assert_eq!(set(&mut p, serde_json::json!({"kind": {"content": "Hi"}})), "Hi");
    assert_eq!(set(&mut p, serde_json::json!({"name": "Title"})), "Title");
    assert_eq!(set(&mut p, serde_json::json!({"kind": {"content": "Bye"}})), "Title");
}

#[test]
fn captions_can_be_retimed_together() {
    use crate::command::ClipTime;
    let mut p = new_project("t");
    let list: Vec<Clip> = (0..3).map(|i| caption("one two three", i * 2, 2, &[])).collect();
    let ids: Vec<ClipId> = list.iter().map(|c| c.id).collect();
    for c in list {
        apply(
            &mut p,
            &Command::InsertClips { at: c.start, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
        )
        .unwrap();
    }
    let items: Vec<ClipTime> = ids.iter().map(|id| ClipTime { id: *id, start: s(9), duration: s(1) }).collect();
    assert!(apply(&mut p, &Command::SetTimes { items }).is_err(), "no overlaps");
    let items = ids.iter().enumerate().map(|(i, id)| ClipTime { id: *id, start: s(i as i64 + 10), duration: s(1) });
    apply(&mut p, &Command::SetTimes { items: items.collect() }).unwrap();
    assert_eq!(captions_of(&p).iter().map(|c| c.1).collect::<Vec<_>>(), [s(10), s(11), s(12)]);
}

// ---------------------------------------------------------------------------
// linked clips, places and ranges

fn run(p: &mut Project, cmd: Command) -> Applied {
    apply(p, &cmd).unwrap_or_else(|e| panic!("{}: {e}", cmd.label()))
}

/// `n` clips of 10 s on the main track, each with its sound separated.
fn linked(n: usize) -> (Project, MediaAsset, Vec<ClipId>) {
    let (mut p, a, ids) = setup(n);
    for id in &ids {
        run(&mut p, Command::SeparateAudio { id: *id });
    }
    (p, a, ids)
}

fn partner(p: &Project, id: ClipId) -> &Clip {
    let l = p.timeline.clip(id).unwrap().link.expect("linked");
    p.timeline.clips().find(|c| c.link == Some(l) && c.id != id).unwrap()
}

fn in_sync(p: &Project) {
    for c in p.timeline.clips().filter(|c| c.link.is_some()) {
        let (a, b) = (c, partner(p, c.id));
        let f = |c: &Clip| {
            let m = c.media().unwrap();
            (c.start, c.duration, m.source_in, m.speed.clone(), m.reversed)
        };
        assert_eq!(f(a), f(b), "{} is out of sync", a.name);
    }
}

fn free(p: &mut Project) {
    run(p, Command::SetEditFlags { flags: EditFlags { magnet: false, linkage: true, ripple_all: false } });
}

fn trim(id: ClipId, edge: Edge, to: Time) -> Command {
    Command::TrimClip { id, edge, new_time: to, ripple: false, unlinked: false }
}

fn lock(p: &mut Project, id: ClipId) {
    let (ti, _) = p.timeline.locate(id).unwrap();
    let flags = TrackFlags { locked: Some(true), ..Default::default() };
    let id = p.timeline.tracks[ti].id;
    run(p, Command::SetTrackFlags { id, flags });
}

#[test]
fn trimming_keeps_later_picture_and_sound_together() {
    let (mut p, _, ids) = linked(2);
    run(&mut p, trim(ids[0], Edge::End, s(6)));
    in_sync(&p);
    assert_eq!(partner(&p, ids[1]).start, s(6));
    run(&mut p, trim(ids[1], Edge::Start, s(8)));
    in_sync(&p);
    assert_eq!((partner(&p, ids[1]).start, partner(&p, ids[1]).duration), (s(6), s(8)));
    run(&mut p, Command::SetSpeed { id: ids[0], speed: Speed::constant(2.0), unlinked: false });
    run(&mut p, Command::SlipClip { id: ids[1], delta: s(-1), unlinked: false });
    run(&mut p, Command::Reverse { ids: vec![ids[1]], unlinked: false });
    in_sync(&p);
    assert_eq!(partner(&p, ids[1]).start, s(3));
}

#[test]
fn a_partner_on_a_locked_track_stops_the_edit() {
    let (mut p, _, ids) = linked(2);
    let sound = partner(&p, ids[1]).id;
    lock(&mut p, sound);
    let before = p.clone();
    assert_eq!(apply(&mut p, &trim(ids[0], Edge::End, s(6))).unwrap_err(), EditError::LinkedLocked);
    let cut = Command::DeleteClips { ids: vec![ids[0]], ripple: false, unlinked: false };
    assert_eq!(apply(&mut p, &cut).unwrap_err(), EditError::LinkedLocked);
    assert_eq!(p, before);
}

#[test]
fn freezing_keeps_sync_before_and_after() {
    let (mut p, _, ids) = linked(2);
    run(&mut p, Command::Freeze { clip: ids[0], at: s(4), duration: s(3), unlinked: false });
    in_sync(&p);
    let m = main_clips(&p);
    assert_eq!(m.iter().map(|c| c.start).collect::<Vec<_>>(), [s(0), s(4), s(7), s(13)]);
    assert!(m[1].link.is_none(), "the still is silent");
    assert_eq!(partner(&p, m[2].id).media().unwrap().source_in, s(4));
    assert_ne!(m[0].link, m[2].link);
}

#[test]
fn alt_edits_only_the_one_clip() {
    let (mut p, _, ids) = linked(2);
    let sound = partner(&p, ids[1]).id;
    // Sound that begins two seconds after its picture stays that way.
    run(&mut p, Command::TrimClip { id: sound, edge: Edge::Start, new_time: s(12), ripple: false, unlinked: true });
    assert_eq!((p.timeline.clip(sound).unwrap().start, p.timeline.clip(ids[1]).unwrap().start), (s(12), s(10)));
    run(&mut p, trim(ids[0], Edge::End, s(7)));
    assert_eq!((p.timeline.clip(sound).unwrap().start, p.timeline.clip(ids[1]).unwrap().start), (s(9), s(7)));
    // The picture's head: what is left of it stays with its sound.
    run(&mut p, Command::TrimClip { id: ids[1], edge: Edge::Start, new_time: s(8), ripple: false, unlinked: true });
    assert_eq!((p.timeline.clip(sound).unwrap().start, p.timeline.clip(ids[1]).unwrap().start), (s(8), s(7)));
}

#[test]
fn free_sound_over_a_main_clip_follows_it() {
    let (mut p, a, ids) = setup(2);
    let mut c = Clip::from_media(&a, Time::ZERO);
    c.duration = s(3);
    c.media_mut().unwrap().audio_only = true;
    let id = c.id;
    run(&mut p, Command::InsertClips { at: s(12), track: TrackTarget::Auto, clips: vec![c], mode: PlaceMode::Auto });
    run(&mut p, trim(ids[0], Edge::End, s(6)));
    assert_eq!(p.timeline.clip(id).unwrap().start, s(8));
}

#[test]
fn a_cut_shares_the_animations() {
    use crate::props::AnimRef;
    let (mut p, _, ids) = setup(1);
    let anim = |secs| Some(AnimRef { preset_id: "fade".into(), duration: s(secs) });
    let ti = p.timeline.main_index().unwrap();
    let a = p.timeline.tracks[ti].clips[0].animations_mut().unwrap();
    (a.in_, a.out, a.combo) = (anim(1), anim(1), anim(5));
    run(&mut p, Command::Split { time: s(4), scope: SplitScope::Clips { ids }, unlinked: false });
    let mut m = main_clips(&p).clone();
    let l = m[0].animations_mut().unwrap().clone();
    let r = m[1].animations_mut().unwrap().clone();
    assert!(l.in_.is_some() && l.out.is_none() && l.combo.is_some());
    assert!(r.in_.is_none() && r.out.is_some() && r.combo.is_none());
}

#[test]
fn cutting_a_curve_does_not_move_the_picture() {
    let (mut p, _, ids) = setup(1);
    let speed = Speed::curve(crate::speed::curve_preset("hero").unwrap(), None);
    run(&mut p, Command::SetSpeed { id: ids[0], speed, unlinked: false });
    let whole = main_clips(&p)[0].clone();
    let shown = |p: &Project, t: Time| {
        let t0 = &p.timeline.tracks[p.timeline.main_index().unwrap()];
        let c = &t0.clips[t0.clip_at(t).unwrap()];
        c.media().unwrap().source_time_at(t - c.start, c.duration)
    };
    let fr = frame(&p);
    let samples: Vec<Time> = (0..100).map(|i| Time(whole.duration.0 * i / 100)).collect();
    let was: Vec<Time> = samples.iter().map(|t| shown(&p, *t)).collect();
    run(&mut p, Command::Split { time: s(1), scope: SplitScope::Main, unlinked: false });
    run(&mut p, Command::Split { time: s(2), scope: SplitScope::Main, unlinked: false });
    for (t, w) in samples.iter().zip(&was) {
        assert!((shown(&p, *t) - *w).abs() <= fr, "{t:?}");
    }
    // Trimming the end leaves the rest alone too.
    run(&mut p, trim(ids[0], Edge::End, Time::from_millis(500)));
    for (t, w) in samples.iter().zip(&was).filter(|(t, _)| **t < Time::from_millis(500)) {
        assert!((shown(&p, *t) - *w).abs() <= fr, "{t:?}");
    }
}

#[test]
fn a_group_move_stops_at_zero_together() {
    let (mut p, a, _) = setup(1);
    let two: Vec<Clip> = (0..2).map(|_| Clip { duration: s(2), ..Clip::from_media(&a, Time::ZERO) }).collect();
    let ids: Vec<ClipId> = two.iter().map(|c| c.id).collect();
    run(&mut p, Command::InsertClips { at: s(3), track: TrackTarget::Auto, clips: two, mode: PlaceMode::Auto });
    let mv = Command::MoveClips { ids: ids.clone(), delta: s(-9), track: None, mode: PlaceMode::Auto, unlinked: false };
    run(&mut p, mv);
    assert_eq!(ids.map(|id| p.timeline.clip(id).unwrap().start), [s(0), s(2)]);
}

trait MapIds {
    fn map<T, F: Fn(ClipId) -> T>(self, f: F) -> Vec<T>;
}
impl MapIds for Vec<ClipId> {
    fn map<T, F: Fn(ClipId) -> T>(self, f: F) -> Vec<T> {
        self.into_iter().map(f).collect()
    }
}

#[test]
fn clips_on_several_tracks_change_track_together() {
    let mut p = new_project("t");
    let text = |at| Clip::new("t", s(at), s(2), ClipKind::Text(TextClip::new("x")));
    let clips = [text(0), text(0), text(0)];
    let ids: Vec<ClipId> = clips.iter().map(|c| c.id).collect();
    for c in clips {
        run(&mut p, Command::InsertClips { at: s(0), track: TrackTarget::Auto, clips: vec![c], mode: PlaceMode::Auto });
    }
    let track = |p: &Project, id: ClipId| p.timeline.tracks[p.timeline.locate(id).unwrap().0].id;
    let row = |p: &Project| p.timeline.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
    let at = |p: &Project, id: ClipId| row(p).iter().position(|t| *t == track(p, id)).unwrap();
    let mut top = ids.clone();
    top.sort_by_key(|id| at(&p, *id));
    // The lower two go up by one; the top-most track keeps its clip.
    let up = track(&p, top[1]);
    run(
        &mut p,
        Command::MoveClips {
            ids: vec![top[2], top[1]],
            delta: s(5),
            track: Some(TrackTarget::Existing { id: up }),
            mode: PlaceMode::Auto,
            unlinked: false,
        },
    );
    assert_eq!(at(&p, top[2]), at(&p, top[1]) + 1);
    assert_eq!(track(&p, top[1]), track(&p, top[0]));
    // Above the top a track is made.
    let up = track(&p, top[1]);
    run(
        &mut p,
        Command::MoveClips {
            ids: vec![top[2], top[1]],
            delta: s(1),
            track: Some(TrackTarget::Existing { id: up }),
            mode: PlaceMode::Auto,
            unlinked: false,
        },
    );
    assert_eq!((at(&p, top[1]), at(&p, top[2]), at(&p, top[0])), (0, 1, 1));
}

#[test]
fn insert_overwrite_and_replace() {
    let (mut p, a, ids) = linked(2);
    let new = |secs| Clip { duration: s(secs), ..Clip::from_media(&a, Time::ZERO) };
    let put = |c: Clip, mode| Command::InsertClips { at: s(4), track: TrackTarget::Main, clips: vec![c], mode };
    let base = p.clone();
    run(&mut p, put(new(3), PlaceMode::Insert));
    let starts = |p: &Project| main_clips(p).iter().map(|c| c.start).collect::<Vec<_>>();
    assert_eq!(starts(&p), [s(0), s(4), s(7), s(13)]);
    in_sync(&p);
    p = base.clone();
    run(&mut p, put(new(3), PlaceMode::Overwrite));
    assert_eq!(starts(&p), [s(0), s(4), s(7), s(10)]);
    assert_eq!(main_clips(&p)[2].media().unwrap().source_in, s(7));
    assert_eq!(p.duration(), s(20));
    p = base;
    let b = video(30);
    run(&mut p, Command::ImportMedia { assets: vec![b.clone()] });
    run(&mut p, put(Clip::from_media(&b, Time::ZERO), PlaceMode::Replace));
    assert_eq!((starts(&p), p.timeline.clip(ids[0]).unwrap().media().unwrap().media), (vec![s(0), s(10)], b.id));
    assert_eq!(partner(&p, ids[0]).media().unwrap().media, b.id, "its sound changes too");
    in_sync(&p);
}

#[test]
fn moving_in_insert_mode_lands_on_what_was_pointed_at() {
    let (mut p, _, ids) = linked(3);
    // A over the middle of C: B, first half of C, A, second half of C.
    let cmd = Command::MoveClips {
        ids: vec![ids[0]],
        delta: s(25),
        track: Some(TrackTarget::Main),
        mode: PlaceMode::Insert,
        unlinked: false,
    };
    run(&mut p, cmd);
    let m: Vec<(ClipId, Time)> = main_clips(&p).iter().map(|c| (c.id, c.start)).collect();
    assert_eq!((m[0], m[1], m[2]), ((ids[1], s(0)), (ids[2], s(10)), (ids[0], s(15))));
    assert_eq!((m[3].1, p.duration()), (s(25), s(30)));
    in_sync(&p);
}

#[test]
fn ripple_delete_moves_partners_and_ranges_cut_all_tracks() {
    let (mut p, _, ids) = linked(3);
    free(&mut p);
    run(&mut p, Command::DeleteClips { ids: vec![ids[1]], ripple: true, unlinked: false });
    in_sync(&p);
    assert_eq!(p.timeline.clip(ids[2]).unwrap().start, s(10));
    run(&mut p, Command::DeleteRange { start: s(4), end: s(12), ripple: true });
    in_sync(&p);
    assert_eq!(main_clips(&p).iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>(), [(s(0), s(4)), (s(4), s(8))]);
    run(&mut p, Command::InsertTime { at: s(2), duration: s(5) });
    in_sync(&p);
    assert_eq!(main_clips(&p).iter().map(|c| c.start).collect::<Vec<_>>(), [s(0), s(7), s(9)]);
    let track = p.timeline.tracks[p.timeline.main_index().unwrap()].id;
    run(&mut p, Command::CloseGaps { track, at: Some(s(3)) });
    in_sync(&p);
    assert_eq!(main_clips(&p)[1].start, s(2));
}

#[test]
fn slide_and_roll_keep_everything_else_in_place() {
    let (mut p, _, ids) = linked(3);
    run(&mut p, trim(ids[0], Edge::End, s(6)));
    run(&mut p, trim(ids[2], Edge::Start, s(20)));
    run(&mut p, Command::SlideClip { id: ids[1], delta: s(3), unlinked: false });
    in_sync(&p);
    let m: Vec<(Time, Time)> = main_clips(&p).iter().map(|c| (c.start, c.duration)).collect();
    assert_eq!(m, [(s(0), s(9)), (s(9), s(10)), (s(19), s(3))]);
    run(&mut p, Command::RollEdit { left: ids[0], right: ids[1], cut: s(30), unlinked: false });
    in_sync(&p);
    assert_eq!(main_clips(&p)[1].start, s(10), "no more source on the left");
}

#[test]
fn pasting_keeps_links_groups_and_lanes() {
    let (mut p, _, ids) = linked(1);
    let (mut v, mut a) = (p.timeline.clip(ids[0]).unwrap().clone(), partner(&p, ids[0]).clone());
    (v.id, a.id) = (ClipId::new(), ClipId::new());
    let (vid, aid) = (v.id, a.id);
    let home = |c: ClipId| Some(p.timeline.tracks[p.timeline.locate(c).unwrap().0].id);
    let lanes = vec![
        PasteLane { track: home(ids[0]), clips: vec![v] },
        PasteLane { track: home(partner(&p, ids[0]).id), clips: vec![a] },
    ];
    let paste = Command::PasteClips { at: s(9), lanes, groups: vec![vec![vid, aid]], mode: PlaceMode::Auto };
    run(&mut p, paste);
    in_sync(&p);
    assert_eq!(partner(&p, vid).id, aid);
    assert_ne!(p.timeline.clip(vid).unwrap().link, p.timeline.clip(ids[0]).unwrap().link);
    assert_eq!((p.timeline.clip(vid).unwrap().start, p.timeline.groups.len()), (s(10), 1));
    assert_eq!(p.timeline.tracks.len(), 2, "the sound found room on its own track");
}

#[test]
fn compounds_keep_their_look_when_undone() {
    let (mut p, a, ids) = linked(2);
    run(&mut p, Command::CreateCompound { ids });
    let id = main_clips(&p)[0].id;
    let look = serde_json::json!({"kind": {"visual": {"position": {"base": {"x": 0.5, "y": 0.0}},
        "scale": {"base": {"x": 0.5, "y": 0.5}}, "opacity": {"base": 0.5}}, "audio": {"volumeDb": {"base": -6.0}}}});
    run(&mut p, Command::SetClipProps { id, patch: look });
    run(&mut p, trim(id, Edge::Start, s(6)));
    run(&mut p, trim(id, Edge::End, s(9)));
    let r = run(&mut p, Command::ExplodeCompound { id });
    assert!(r.notices.is_empty(), "{:?}", r.notices);
    in_sync(&p);
    let m = main_clips(&p);
    assert_eq!(m.iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>(), [(s(0), s(4)), (s(4), s(5))]);
    let v = m[0].visual().unwrap();
    assert_eq!((v.position.base.x, v.scale.base.x, v.opacity.base), (0.5, 0.5, 0.5));
    assert_eq!(m[0].audio().unwrap().volume_db.base, -6.0);
    // Media inside a compound goes when the media goes.
    let ids: Vec<ClipId> = p.timeline.clips().map(|c| c.id).collect();
    run(&mut p, Command::CreateCompound { ids });
    run(&mut p, Command::RemoveMedia { ids: vec![a.id] });
    assert_eq!(p.timeline.clips().count(), 0);
}

#[test]
fn replacing_media_keeps_the_place_in_the_source() {
    let (mut p, _, ids) = setup(1);
    run(&mut p, trim(ids[0], Edge::Start, s(4)));
    let (long, short) = (video(20), video(3));
    run(&mut p, Command::ImportMedia { assets: vec![long.clone(), short.clone()] });
    run(&mut p, Command::ReplaceClipMedia { clip: ids[0], media: long.id });
    let of = |p: &Project| (main_clips(p)[0].media().unwrap().source_in, main_clips(p)[0].duration);
    assert_eq!(of(&p), (s(4), s(6)));
    run(&mut p, Command::ReplaceClipMedia { clip: ids[0], media: short.id });
    assert_eq!(of(&p), (s(0), s(3)));
}

#[test]
fn attributes_travel_by_their_own_flags() {
    let mut p = new_project("t");
    let mut a = Clip::new("a", s(0), s(5), ClipKind::Text(TextClip::new("a")));
    let b = Clip::new("b", s(0), s(1), ClipKind::Text(TextClip::new("b")));
    if let ClipKind::Text(t) = &mut a.kind {
        t.style.font_size = 99.0;
        t.effects = vec![serde_json::from_value(serde_json::json!({"effectId": "blur", "params": {}})).unwrap()];
        t.animation.in_ = Some(crate::props::AnimRef { preset_id: "fade".into(), duration: s(3) });
    }
    let id = b.id;
    run(&mut p, Command::InsertClips { at: s(0), track: TrackTarget::Auto, clips: vec![b], mode: PlaceMode::Auto });
    let paste = |p: &mut Project, mask| {
        run(p, Command::PasteAttributes { ids: vec![id], source: Box::new(a.clone()), mask });
        match &p.timeline.clip(id).unwrap().kind {
            ClipKind::Text(t) => t.clone(),
            _ => unreachable!(),
        }
    };
    let t = paste(&mut p, AttrMask { effects: true, ..Default::default() });
    assert_eq!((t.effects.len(), t.style.font_size == 99.0), (1, false));
    let t = paste(&mut p, AttrMask { text_style: true, animation: true, ..Default::default() });
    assert_eq!(t.style.font_size, 99.0);
    assert_eq!(t.animation.in_.unwrap().duration, s(1), "no longer than the clip");
}

#[test]
fn chosen_tracks_stay_and_lost_transitions_are_told() {
    let (mut p, _, ids) = setup(2);
    run(&mut p, Command::SetTransition { clip: ids[0], transition: Some(Transition::new("mix", s(1))) });
    let main = p.timeline.tracks[p.timeline.main_index().unwrap()].id;
    let above = |ids, id| Command::MoveClips {
        ids,
        delta: Time::ZERO,
        track: Some(TrackTarget::NewAbove { id }),
        mode: PlaceMode::Auto,
        unlinked: false,
    };
    let r = run(&mut p, above(vec![ids[1]], main));
    assert_eq!(r.notices, ["Transition removed"]);
    // A track above an empty one stays there although the lower one is free.
    let lower = p.timeline.tracks[p.timeline.locate(ids[1]).unwrap().0].id;
    run(&mut p, Command::AddTrack { kind: TrackKind::Video, index: Some(1) });
    run(&mut p, above(vec![ids[1]], lower));
    let at = p.timeline.locate(ids[1]).unwrap().0;
    run(&mut p, trim(ids[1], Edge::End, s(15)));
    assert_eq!(p.timeline.locate(ids[1]).unwrap().0, at);
    assert!(p.timeline.main_index().unwrap() > at + 1);
}

#[test]
fn track_settings_come_back_on_undo() {
    let (p, _, ids) = setup(1);
    let mut ed = Editor::new(p);
    let id = ed.project().timeline.tracks[ed.project().timeline.main_index().unwrap()].id;
    let flags = TrackFlags { solo: Some(true), height: Some(90), color: Some("#ff0000".into()), ..Default::default() };
    ed.apply(&Command::SetTrackFlags { id, flags }).unwrap();
    let audio = TrackAudio { volume_db: -6.0, pan: 0.5, ..Default::default() };
    ed.apply(&Command::SetTrackAudio { id, audio }).unwrap();
    assert_eq!(ed.project().timeline.track(id).unwrap().volume_db, -6.0);
    ed.undo().unwrap();
    ed.undo().unwrap();
    let t = ed.project().timeline.track(id).unwrap();
    assert!(!t.solo && t.height.is_none() && t.color.is_none() && t.volume_db == 0.0);
    assert_eq!(t.clips[0].id, ids[0]);
}

#[test]
fn compounds_are_edited_from_inside_and_play_faster() {
    let (mut p, _, ids) = setup(3);
    run(&mut p, Command::CreateCompound { ids: ids.clone() });
    let outer = main_clips(&p)[0].clone();
    let whole = outer.duration;
    let inside = Command::DeleteClips { ids: vec![ids[1]], ripple: true, unlinked: false };
    let r = run(&mut p, Command::InCompound { path: vec![outer.id], command: Box::new(inside) });
    assert!(r.undoable);
    let c = main_clips(&p)[0].clone();
    assert!(c.duration < whole);
    let ClipKind::Compound(cc) = &c.kind else { panic!("compound") };
    assert_eq!(cc.timeline.duration(), c.duration);
    // Twice as fast, then back into its parts.
    run(&mut p, Command::SetSpeed { id: c.id, speed: Speed::constant(2.0), unlinked: false });
    assert_eq!(main_clips(&p)[0].duration, Time(c.duration.0 / 2));
    run(&mut p, Command::ExplodeCompound { id: c.id });
    let m = main_clips(&p);
    assert_eq!(m.len(), 2);
    assert!((m[1].end().0 - c.duration.0 / 2).abs() < 4);
    assert!(m.iter().all(|c| (c.media().unwrap().speed.mean_rate() - 2.0).abs() < 1e-6));
}

#[test]
fn bins_hold_media_until_removed() {
    let (mut p, a, _) = setup(1);
    let bin = crate::project::Bin { id: "b".into(), name: "Day 1".into(), parent: None };
    run(&mut p, Command::SetBins { bins: vec![bin] });
    let patch = MediaPatch { bin: Some("b".into()), label: Some("red".into()), ..Default::default() };
    run(&mut p, Command::SetMediaProps { ids: vec![a.id], patch });
    assert_eq!(p.media[&a.id].bin.as_deref(), Some("b"));
    run(&mut p, Command::SetBins { bins: vec![] });
    assert_eq!(p.media[&a.id].bin, None);
}

#[test]
fn history_can_be_jumped_through() {
    let mut ed = Editor::new(Project::new("h"));
    let mut states = vec![ed.project().timeline.clone()];
    for kind in [TrackKind::Text, TrackKind::Audio, TrackKind::Sticker] {
        ed.apply(&Command::AddTrack { kind, index: None }).unwrap();
        states.push(ed.project().timeline.clone());
    }
    assert_eq!((ed.history().labels.len(), ed.history().applied), (3, 3));
    let r = ed.history_jump(0).unwrap();
    assert_eq!(r.rev, ed.rev());
    assert_eq!(ed.project().timeline, states[0]);
    ed.history_jump(3).unwrap();
    assert_eq!(ed.project().timeline, states[3]);
    ed.history_jump(1).unwrap();
    assert_eq!(ed.project().timeline, states[1]);
    assert!(ed.history_jump(9).is_err() && ed.history_jump(1).is_err());
}

/// A compound inside a compound, open at the inner one: what an edit there
/// does to the shown timeline, and undo across the levels.
#[test]
fn a_compound_is_opened_and_edited_like_the_project() {
    let (p, _, ids) = setup(3);
    let mut ed = Editor::new(p);
    ed.apply(&Command::CreateCompound { ids: ids.clone() }).unwrap();
    let outer = main_clips(ed.project())[0].clone();
    ed.apply(&Command::SetSpeed { id: outer.id, speed: Speed::constant(2.0), unlinked: false }).unwrap();
    assert_eq!(ed.open_scope(&[outer.id], s(2)).unwrap(), s(4), "twice as fast");
    assert_eq!(main_clips(&ed.view()).len(), 3);
    assert!(ed.open_scope(&[ids[0]], s(0)).is_err(), "only compounds open");

    ed.apply(&Command::CreateCompound { ids: vec![ids[0], ids[1]] }).unwrap();
    let inner = main_clips(&ed.view())[0].clone();
    ed.open_scope(&[outer.id, inner.id], s(4)).unwrap();
    let names: Vec<_> = ed.full_snapshot().scope.iter().map(|s| s.id).collect();
    assert_eq!(names, [outer.id, inner.id]);

    // The reply speaks about the shown timeline only.
    let r = ed.apply(&Command::DeleteClips { ids: vec![ids[1]], ripple: true, unlinked: false }).unwrap();
    assert!(!r.reload);
    assert!(r.changes.iter().any(|c| matches!(c, EntityChange::ClipRemove { id } if *id == ids[1])));
    assert!(!r.changes.iter().any(|c| matches!(c, EntityChange::ClipUpsert { clip, .. } if clip.id == outer.id)));
    assert_eq!(main_clips(&ed.view()).len(), 1);
    assert!(main_clips(ed.project())[0].duration < outer.duration, "the clip outside got shorter");

    // Files belong to the project wherever they are added.
    let extra = MediaAsset { id: MediaId::new(), ..ed.project().media[0].clone() };
    let clip = Clip::from_media(&extra, s(0));
    let import = Command::ImportMedia { assets: vec![extra.clone()] };
    let insert =
        Command::InsertClips { at: s(0), track: TrackTarget::Auto, clips: vec![clip], mode: PlaceMode::default() };
    ed.apply(&Command::Batch { label: "Add".into(), commands: vec![import, insert] }).unwrap();
    assert!(ed.project().media.contains_key(&extra.id));
    assert_eq!(main_clips(ed.project()).len(), 1);
    assert_eq!(ed.view().timeline.clips().count(), 2);

    // Undo stays while something changes here, then goes to where it happens.
    assert!(!ed.undo().unwrap().reload);
    assert!(!ed.undo().unwrap().reload);
    let r = ed.undo().unwrap();
    assert!(r.reload, "the inner compound is gone");
    assert_eq!(ed.scope(), [outer.id]);
    assert_eq!(main_clips(&ed.view()).len(), 3);
    assert!(ed.undo().unwrap().reload, "the speed is changed outside");
    assert_eq!(ed.scope(), []);
    assert_eq!(*ed.view(), *ed.project());
    while ed.redo().is_ok() {}
    assert_eq!(main_clips(ed.project()).len(), 1);
}

#[test]
fn times_are_carried_in_and_out_of_a_compound() {
    let (p, _, ids) = setup(3);
    let mut ed = Editor::new(p);
    ed.apply(&Command::CreateCompound { ids: vec![ids[1]] }).unwrap();
    let c = main_clips(ed.project())[1].clone();
    let t = ed.open_scope(&[c.id], c.start + s(1)).unwrap();
    assert_eq!(t, s(1));
    assert_eq!(ed.open_scope(&[], t).unwrap(), c.start + s(1));
    assert_eq!(ed.open_scope(&[c.id], s(0)).unwrap(), s(0), "outside the clip: its nearest edge");
}
