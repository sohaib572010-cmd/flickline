//! Property tests: random command sequences preserve invariants; every
//! applied command is exactly undoable; serialization round-trips.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::{ClipId, MediaId, Time};
use cl_model::patch::apply_patch;
use cl_model::*;
use proptest::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static OK: AtomicUsize = AtomicUsize::new(0);
static ERR: AtomicUsize = AtomicUsize::new(0);
static OK_KINDS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn asset(kind: MediaKind, secs: i64, seed: u128) -> MediaAsset {
    MediaAsset {
        id: MediaId::from_u128(seed),
        name: format!("m{seed}"),
        path: format!("/m/{seed}"),
        rel_path: None,
        kind,
        info: ProbeInfo {
            duration: Time::from_secs(secs),
            width: 1280,
            height: 720,
            has_video: kind != MediaKind::Audio,
            has_audio: kind != MediaKind::Image,
            ..Default::default()
        },
        content_hash: "x".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    }
}

fn base() -> Project {
    let mut p = new_project("prop");
    for a in [
        asset(MediaKind::Video, 8, 1),
        asset(MediaKind::Image, 0, 2),
        asset(MediaKind::Audio, 20, 3),
        asset(MediaKind::Video, 3, 4),
    ] {
        p.media.insert(a.id, a);
    }
    p
}

#[derive(Debug, Clone)]
enum Op {
    Insert { media: u8, at: u16, target: u8 },
    InsertText { at: u16, dur: u8 },
    Move { pick: u16, delta: i16, target: u8 },
    Trim { pick: u16, start: bool, to: i16 },
    Split { at: u16, all: bool },
    Delete { pick: u16, ripple: bool },
    DeleteSide { at: u16, left: bool },
    Speed { pick: u16, rate: u8 },
    Transition { pick: u16, dur: u8 },
    Separate { pick: u16 },
    Freeze { pick: u16, at: u16 },
    Compound { a: u16, b: u16 },
    Explode { pick: u16 },
    Flags { magnet: bool, linkage: bool },
    Group { a: u16, b: u16 },
    Reverse { pick: u16 },
    Roll { pick: u16, delta: i16 },
    Slip { pick: u16, delta: i16 },
    Opacity { pick: u16, v: u8 },
    Keyframe { pick: u16, t: u8, v: u8 },
    Lock { track: u8, lock: bool },
    Slide { pick: u16, delta: i16 },
    Curve { pick: u16, preset: u8 },
    Range { at: u16, len: u8, ripple: bool },
    Gap { at: u16, len: u8 },
    CloseGaps { track: u8 },
    Paste { a: u16, b: u16, at: u16, mode: u8 },
    Replace { pick: u16, media: u8 },
    Mode { op: Box<Op>, mode: u8, unlinked: bool },
}

fn mode(m: u8) -> PlaceMode {
    [PlaceMode::Auto, PlaceMode::Insert, PlaceMode::Overwrite, PlaceMode::Replace][m as usize % 4]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => plain_op(),
        1 => (plain_op(), 0u8..4, any::<bool>()).prop_map(|(o, mode, unlinked)| Op::Mode { op: Box::new(o), mode, unlinked }),
    ]
}

/// Edits that keep linked clips together.
fn plain_op() -> impl Strategy<Value = Op> {
    prop_oneof![more_ops(), basic_op(), basic_op(), basic_op()]
}

fn more_ops() -> impl Strategy<Value = Op> {
    prop_oneof![
        (any::<u16>(), -50i16..50).prop_map(|(pick, delta)| Op::Slide { pick, delta }),
        (any::<u16>(), 0u8..7).prop_map(|(pick, preset)| Op::Curve { pick, preset }),
        (0u16..400, 1u8..100, any::<bool>()).prop_map(|(at, len, ripple)| Op::Range { at, len, ripple }),
        (0u16..400, 1u8..50).prop_map(|(at, len)| Op::Gap { at, len }),
        any::<u8>().prop_map(|track| Op::CloseGaps { track }),
        (any::<u16>(), any::<u16>(), 0u16..400).prop_map(|(a, b, at)| Op::Paste { a, b, at, mode: 0 }),
        (any::<u16>(), 0u8..4).prop_map(|(pick, media)| Op::Replace { pick, media }),
    ]
}

fn basic_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0u8..4, 0u16..400, 0u8..4).prop_map(|(media, at, target)| Op::Insert { media, at, target }),
        (0u16..400, 1u8..60).prop_map(|(at, dur)| Op::InsertText { at, dur }),
        (any::<u16>(), -200i16..200, 0u8..4).prop_map(|(pick, delta, target)| Op::Move { pick, delta, target }),
        (any::<u16>(), any::<bool>(), -100i16..400).prop_map(|(pick, start, to)| Op::Trim { pick, start, to }),
        (0u16..400, any::<bool>()).prop_map(|(at, all)| Op::Split { at, all }),
        (any::<u16>(), any::<bool>()).prop_map(|(pick, ripple)| Op::Delete { pick, ripple }),
        (0u16..400, any::<bool>()).prop_map(|(at, left)| Op::DeleteSide { at, left }),
        (any::<u16>(), 1u8..40).prop_map(|(pick, rate)| Op::Speed { pick, rate }),
        (any::<u16>(), 1u8..50).prop_map(|(pick, dur)| Op::Transition { pick, dur }),
        any::<u16>().prop_map(|pick| Op::Separate { pick }),
        (any::<u16>(), 0u16..400).prop_map(|(pick, at)| Op::Freeze { pick, at }),
        (any::<u16>(), any::<u16>()).prop_map(|(a, b)| Op::Compound { a, b }),
        any::<u16>().prop_map(|pick| Op::Explode { pick }),
        (any::<bool>(), any::<bool>()).prop_map(|(magnet, linkage)| Op::Flags { magnet, linkage }),
        (any::<u16>(), any::<u16>()).prop_map(|(a, b)| Op::Group { a, b }),
        any::<u16>().prop_map(|pick| Op::Reverse { pick }),
        (any::<u16>(), -50i16..50).prop_map(|(pick, delta)| Op::Roll { pick, delta }),
        (any::<u16>(), -50i16..50).prop_map(|(pick, delta)| Op::Slip { pick, delta }),
        (any::<u16>(), 0u8..=100).prop_map(|(pick, v)| Op::Opacity { pick, v }),
        (any::<u16>(), any::<u8>(), 0u8..=100).prop_map(|(pick, t, v)| Op::Keyframe { pick, t, v }),
        (any::<u8>(), any::<bool>()).prop_map(|(track, lock)| Op::Lock { track, lock }),
    ]
}

/// Tenths of a second.
fn ds(v: i64) -> Time {
    Time::from_millis(v * 100)
}

fn pick(p: &Project, i: u16) -> Option<ClipId> {
    let all: Vec<ClipId> = p.timeline.clips().map(|c| c.id).collect();
    if all.is_empty() { None } else { Some(all[i as usize % all.len()]) }
}

fn to_command(p: &Project, op: &Op) -> Option<Command> {
    let main_id = p.timeline.tracks[p.timeline.main_index()?].id;
    let target = |t: u8| match t {
        0 => TrackTarget::Auto,
        1 => TrackTarget::Main,
        2 => TrackTarget::NewAbove { id: main_id },
        _ => TrackTarget::Existing { id: main_id },
    };
    Some(match op {
        Op::Insert { media, at, target: t } => {
            let a = p.media.get_index(*media as usize % p.media.len())?.1;
            Command::InsertClips {
                at: ds(i64::from(*at)),
                track: target(*t),
                clips: vec![Clip::from_media(a, Time::ZERO)],
                mode: Default::default(),
            }
        }
        Op::InsertText { at, dur } => Command::InsertClips {
            at: ds(i64::from(*at)),
            track: TrackTarget::Auto,
            clips: vec![Clip::new("t", Time::ZERO, ds(i64::from(*dur)), ClipKind::Text(TextClip::new("x")))],
            mode: Default::default(),
        },
        Op::Move { pick: i, delta, target: t } => Command::MoveClips {
            ids: vec![pick(p, *i)?],
            delta: ds(i64::from(*delta)),
            track: if *t == 0 { None } else { Some(target(*t)) },
            mode: Default::default(),
            unlinked: false,
        },
        Op::Trim { pick: i, start, to } => Command::TrimClip {
            id: pick(p, *i)?,
            edge: if *start { Edge::Start } else { Edge::End },
            new_time: ds(i64::from(*to)),
            ripple: *to % 2 == 0,
            unlinked: false,
        },
        Op::Split { at, all } => Command::Split {
            time: ds(i64::from(*at)),
            scope: if *all { SplitScope::AllTracks } else { SplitScope::Main },
            unlinked: false,
        },
        Op::Delete { pick: i, ripple } => {
            Command::DeleteClips { ids: vec![pick(p, *i)?], ripple: *ripple, unlinked: false }
        }
        Op::DeleteSide { at, left } => {
            if *left {
                Command::DeleteLeft { time: ds(i64::from(*at)), ids: vec![], unlinked: false }
            } else {
                Command::DeleteRight { time: ds(i64::from(*at)), ids: vec![], unlinked: false }
            }
        }
        Op::Speed { pick: i, rate } => {
            Command::SetSpeed { id: pick(p, *i)?, speed: Speed::constant(f64::from(*rate) / 10.0), unlinked: false }
        }
        Op::Transition { pick: i, dur } => {
            Command::SetTransition { clip: pick(p, *i)?, transition: Some(Transition::new("mix", ds(i64::from(*dur)))) }
        }
        Op::Separate { pick: i } => Command::SeparateAudio { id: pick(p, *i)? },
        Op::Freeze { pick: i, at } => Command::Freeze {
            clip: pick(p, *i)?,
            at: ds(i64::from(*at)),
            duration: Time::from_secs(1),
            unlinked: false,
        },
        Op::Compound { a, b } => Command::CreateCompound { ids: vec![pick(p, *a)?, pick(p, *b)?] },
        Op::Explode { pick: i } => Command::ExplodeCompound { id: pick(p, *i)? },
        Op::Flags { magnet, linkage } => {
            Command::SetEditFlags { flags: EditFlags { magnet: *magnet, linkage: *linkage, ripple_all: false } }
        }
        Op::Group { a, b } => Command::Group { ids: vec![pick(p, *a)?, pick(p, *b)?] },
        Op::Reverse { pick: i } => Command::Reverse { ids: vec![pick(p, *i)?], unlinked: false },
        Op::Roll { pick: i, delta } => {
            let id = pick(p, *i)?;
            let (ti, ci) = p.timeline.locate(id)?;
            let next = p.timeline.tracks[ti].clips.get(ci + 1)?;
            let c = &p.timeline.tracks[ti].clips[ci];
            Command::RollEdit { left: id, right: next.id, cut: c.end() + ds(i64::from(*delta)), unlinked: false }
        }
        Op::Slip { pick: i, delta } => {
            Command::SlipClip { id: pick(p, *i)?, delta: ds(i64::from(*delta)), unlinked: false }
        }
        Op::Opacity { pick: i, v } => Command::SetClipProps {
            id: pick(p, *i)?,
            patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": f32::from(*v) / 100.0}}}}),
        },
        Op::Keyframe { pick: i, t, v } => {
            let id = pick(p, *i)?;
            let c = p.timeline.clip(id)?;
            c.visual()?;
            let tt = Time((c.duration.0 as f64 * f64::from(*t) / 255.0) as i64);
            Command::SetKeyframe {
                clip: id,
                path: "kind.visual.opacity".into(),
                t: tt,
                value: KfValue::Scalar(f32::from(*v) / 100.0),
                interp: None,
            }
        }
        Op::Slide { pick: i, delta } => {
            Command::SlideClip { id: pick(p, *i)?, delta: ds(i64::from(*delta)), unlinked: false }
        }
        Op::Curve { pick: i, preset } => {
            let name = cl_model::speed::CURVE_PRESETS[*preset as usize % 7];
            let speed = Speed::curve(cl_model::speed::curve_preset(name)?, Some(name.into()));
            Command::SetSpeed { id: pick(p, *i)?, speed, unlinked: false }
        }
        Op::Range { at, len, ripple } => Command::DeleteRange {
            start: ds(i64::from(*at)),
            end: ds(i64::from(*at) + i64::from(*len)),
            ripple: *ripple,
        },
        Op::Gap { at, len } => Command::InsertTime { at: ds(i64::from(*at)), duration: ds(i64::from(*len)) },
        Op::CloseGaps { track } => {
            Command::CloseGaps { track: p.timeline.tracks[*track as usize % p.timeline.tracks.len()].id, at: None }
        }
        Op::Paste { a, b, at, mode: m } => {
            let ids = [pick(p, *a)?, pick(p, *b)?];
            let from = ids.iter().filter_map(|id| p.timeline.clip(*id)).map(|c| c.start).min()?;
            // Whole links, as the editor copies them.
            let links: Vec<_> = ids.iter().filter_map(|id| p.timeline.clip(*id)?.link).collect();
            let takes = |c: &Clip| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l));
            let lanes = p.timeline.tracks.iter().map(|t| PasteLane {
                track: Some(t.id),
                clips: t
                    .clips
                    .iter()
                    .filter(|c| takes(c))
                    .map(|c| Clip { id: ClipId::new(), start: (c.start - from).max(Time::ZERO), ..c.clone() })
                    .collect(),
            });
            Command::PasteClips { at: ds(i64::from(*at)), lanes: lanes.collect(), groups: vec![], mode: mode(*m) }
        }
        Op::Replace { pick: i, media } => {
            let media = p.media.get_index(*media as usize % p.media.len())?.1.id;
            Command::ReplaceClipMedia { clip: pick(p, *i)?, media }
        }
        Op::Mode { op, mode: m, unlinked: alone } => {
            let mut cmd = to_command(p, op)?;
            match &mut cmd {
                Command::InsertClips { mode: x, .. } | Command::PasteClips { mode: x, .. } => *x = mode(*m),
                Command::MoveClips { mode: x, unlinked, .. } => (*x, *unlinked) = (mode(*m), *alone),
                Command::TrimClip { unlinked, .. }
                | Command::RollEdit { unlinked, .. }
                | Command::SlideClip { unlinked, .. }
                | Command::SlipClip { unlinked, .. }
                | Command::DeleteClips { unlinked, .. }
                | Command::SetSpeed { unlinked, .. }
                | Command::Freeze { unlinked, .. }
                | Command::Reverse { unlinked, .. }
                | Command::DeleteLeft { unlinked, .. }
                | Command::DeleteRight { unlinked, .. }
                | Command::Split { unlinked, .. } => *unlinked = *alone,
                _ => {}
            }
            cmd
        }
        Op::Lock { track, lock } => {
            let t = &p.timeline.tracks[*track as usize % p.timeline.tracks.len()];
            Command::SetTrackFlags { id: t.id, flags: TrackFlags { locked: Some(*lock), ..Default::default() } }
        }
    })
}

/// The timeline in a few lines.
fn brief(p: &Project) -> String {
    use std::fmt::Write as _;
    let mut s = format!("{:?}\n", p.settings.edit);
    for t in &p.timeline.tracks {
        let _ = write!(s, "{:?} main:{} locked:{} ", t.kind, t.is_main, t.locked);
        for c in &t.clips {
            let l = c.link.map_or(String::new(), |l| l.to_string().split_off(30));
            let _ = write!(s, " {}..{}({l})", c.start.0 / 70_560_000, c.end().0 / 70_560_000);
        }
        s.push('\n');
    }
    s
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(10_000)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), max_shrink_iters: 2000, ..ProptestConfig::default() })]

    #[test]
    fn commands_preserve_invariants_and_undo_exactly(ops in proptest::collection::vec(op(), 1..24)) {
        let mut p = base();
        let mut history: Vec<(Project, StatePatch)> = Vec::new();
        for o in &ops {
            let Some(cmd) = to_command(&p, o) else { continue };
            let before = p.clone();
            let done = apply(&mut p, &cmd);
            if let Err(e @ EditError::Invariant(_)) = &done {
                return Err(TestCaseError::fail(format!("{cmd:?} broke the project: {e:?}")));
            }
            if let Ok(applied) = done {
                OK.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut k) = OK_KINDS.lock() { let l = cmd.label(); if !k.contains(&l) { k.push(l); } }
                let v = validate(&p);
                prop_assert!(v.is_empty(), "invariants broken after {:?}: {:?}", cmd.label(), v);
                // Undo restores exactly; redo re-applies exactly.
                let mut q = p.clone();
                apply_patch(&mut q, &applied.backward);
                prop_assert_eq!(&q, &before, "undo of {} not exact", cmd.label());
                apply_patch(&mut q, &applied.forward);
                prop_assert_eq!(&q, &p, "redo of {} not exact", cmd.label());
                history.push((before, applied.backward));
            } else { ERR.fetch_add(1, Ordering::Relaxed); prop_assert_eq!(&p, &before, "failed command mutated state") }
        }
        // Undo everything in reverse order.
        while let Some((before, back)) = history.pop() {
            apply_patch(&mut p, &back);
            prop_assert_eq!(&p, &before);
        }
        // Serialization round trip.
        let json = serde_json::to_string(&p).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let back: Project = serde_json::from_str(&json).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(back, p);
    }

    /// Without Alt, picture and sound of a clip never drift apart.
    #[test]
    fn linked_clips_stay_in_sync(ops in proptest::collection::vec(plain_op(), 1..24)) {
        let mut p = base();
        let (v, w) = (Clip::from_media(&p.media[0], Time::ZERO), Clip::from_media(&p.media[3], Time::ZERO));
        let ids = [v.id, w.id];
        for c in [v, w] {
            let cmd = Command::InsertClips { at: Time::from_secs(90), track: TrackTarget::Main, clips: vec![c], mode: PlaceMode::Auto };
            prop_assert!(apply(&mut p, &cmd).is_ok());
        }
        for id in ids {
            let done = apply(&mut p, &Command::SeparateAudio { id });
            prop_assert!(done.is_ok());
        }
        for o in &ops {
            let Some(cmd) = to_command(&p, o) else { continue };
            // Compounds may hold both members.
            if matches!(cmd, Command::ExplodeCompound { .. }) { continue }
            let before = p.clone();
            if apply(&mut p, &cmd).is_err() { continue }
            let mut seen: std::collections::HashMap<_, &Clip> = Default::default();
            for c in p.timeline.clips() {
                let Some(l) = c.link else { continue };
                let Some(d) = seen.insert(l, c) else { continue };
                let (Some(a), Some(b)) = (c.media(), d.media()) else { continue };
                prop_assert_eq!((c.start, c.duration), (d.start, d.duration), "{:?} on\n{}gives\n{}", &cmd, brief(&before), brief(&p));
                prop_assert_eq!((a.source_in, &a.speed, a.reversed), (b.source_in, &b.speed, b.reversed), "{:?}", &cmd);
            }
        }
    }

    #[test]
    fn editor_undo_redo_full_history(ops in proptest::collection::vec(op(), 1..16)) {
        let mut ed = Editor::new(base());
        let start = ed.project().clone();
        for o in &ops {
            let Some(cmd) = to_command(ed.project(), o) else { continue };
            let _ = ed.apply(&cmd);
        }
        let end = ed.project().clone();
        while ed.undo().is_ok() {}
        // Everything the user can see on the timeline is undone, whatever the
        // flags do; only the flags themselves stay as they are now.
        prop_assert_eq!(&ed.project().timeline, &start.timeline);
        prop_assert_eq!(ed.project().settings.edit, end.settings.edit);
        while ed.redo().is_ok() {}
        prop_assert_eq!(ed.project(), &end);
    }

    /// The preview of a gesture is exactly what committing it gives, and a
    /// gesture is one undo step (none when nothing changed).
    #[test]
    fn live_view_equals_commit(setup in proptest::collection::vec(op(), 1..12), o in op()) {
        let mut ed = Editor::new(base());
        for s in &setup {
            if let Some(cmd) = to_command(ed.project(), s) { let _ = ed.apply(&cmd); }
        }
        let Some(cmd) = to_command(ed.project(), &o) else { return Ok(()) };
        // Commands that create ids differ between runs.
        let creates = matches!(o, Op::Mode { .. } | Op::Range { .. } | Op::Gap { .. } | Op::Paste { .. } | Op::Split { .. } | Op::Separate { .. } | Op::Freeze { .. } | Op::Compound { .. }
            | Op::Explode { .. } | Op::Group { .. } | Op::Insert { .. } | Op::InsertText { .. } | Op::Move { .. } | Op::Keyframe { .. });
        let before = ed.project().clone();
        let (rev, steps) = (ed.rev(), ed.undo_stack().len());
        let mut live = LiveSession::new(1, ed.snapshot());
        let shown = live.update(1, vec![cmd.clone()], true);
        prop_assert_eq!(ed.project(), &before);
        match ed.commit_gesture("g".into(), vec![cmd]) {
            Err(_) => prop_assert!(shown.is_err()),
            Ok(r) => {
                prop_assert!(shown.is_ok(), "{:?}", shown);
                // Tracks made on the way get an id of their own each time.
                let known = |p: &Project| {
                    let mut p = p.clone();
                    for (i, t) in p.timeline.tracks.iter_mut().enumerate() {
                        if before.timeline.track(t.id).is_none() { t.id = before.timeline.tracks[0].id; t.name = Some(format!("new {i}")); }
                    }
                    p
                };
                if !creates { prop_assert!(known(live.view()) == known(ed.project()), "preview differs from commit"); }
                if ed.project() == &before {
                    prop_assert_eq!(r.rev, rev);
                    prop_assert_eq!(ed.undo_stack().len(), steps);
                } else {
                    prop_assert_eq!(r.rev, rev + 1);
                    // Flags alone are not an undo step.
                    if ed.undo_stack().len() > steps {
                        prop_assert!(ed.undo().is_ok());
                    }
                    prop_assert!(ed.project().timeline == before.timeline, "one undo does not restore");
                }
            }
        }
    }
}

#[test]
fn zz_property_suite_exercised_edits() {
    // Runs after the property tests in the same binary when single-threaded;
    // standalone it simply runs a short sequence to make the counters meaningful.
    let mut p = base();
    for o in [
        Op::Insert { media: 0, at: 0, target: 1 },
        Op::Insert { media: 1, at: 0, target: 0 },
        Op::Split { at: 30, all: true },
    ] {
        if let Some(c) = to_command(&p, &o) {
            assert!(apply(&mut p, &c).is_ok(), "{}", c.label());
        }
    }
    eprintln!(
        "property stats: ok={} err={} kinds={:?}",
        OK.load(Ordering::Relaxed),
        ERR.load(Ordering::Relaxed),
        OK_KINDS.lock().map_or_default(|k| k.clone())
    );
}
