//! Shared test vectors for the TypeScript ports of model logic (PLAN §15).
//! `UPDATE_VECTORS=1 cargo test -p cl-model --test vectors` regenerates
//! `ui/tests/vectors/*.json`; otherwise the files must match.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::{MediaId, Time, Vec2};
use cl_model::{EasePreset, Interp, MediaClip, Speed, SpeedPoint, speed::CURVE_PRESETS, speed::curve_preset};
use serde_json::json;
use std::path::PathBuf;

fn check(name: &str, value: &serde_json::Value) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/vectors").join(name);
    let text = serde_json::to_string_pretty(value).unwrap() + "\n";
    if std::env::var("UPDATE_VECTORS").is_ok_and(|v| v == "1") || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let on_disk = std::fs::read_to_string(&path).unwrap();
    assert_eq!(on_disk, text, "{name} is stale: run UPDATE_VECTORS=1 cargo test -p cl-model --test vectors");
}

#[test]
fn easing_vectors() {
    let presets: Vec<EasePreset> = serde_json::from_value(json!([
        "linear",
        "easeIn",
        "easeOut",
        "easeInOut",
        "inQuad",
        "outQuad",
        "inOutQuad",
        "inCubic",
        "outCubic",
        "inOutCubic",
        "inExpo",
        "outExpo",
        "inOutExpo",
        "inBack",
        "outBack",
        "inOutBack",
        "outElastic",
        "outBounce"
    ]))
    .unwrap();
    let mut interps: Vec<Interp> = presets.into_iter().map(|preset| Interp::Ease { preset }).collect();
    interps.push(Interp::Linear);
    interps.push(Interp::Bezier { out: Vec2::new(0.42, 0.0), in_: Vec2::new(0.58, 1.0) });
    interps.push(Interp::Bezier { out: Vec2::new(0.3, -0.4), in_: Vec2::new(0.7, 1.4) });
    let xs: Vec<f32> = (0..=20).map(|i| i as f32 / 20.0).collect();
    let cases: Vec<_> = interps
        .iter()
        .map(|i| {
            let ys: Vec<f64> = xs.iter().map(|&x| (f64::from(i.apply(x)) * 1e6).round() / 1e6).collect();
            json!({ "interp": i, "ys": ys })
        })
        .collect();
    check("easing.json", &json!({ "xs": xs, "cases": cases }));
}

#[test]
fn placement_vectors() {
    use cl_core::{ClipId, Time};
    use cl_model::{Clip, ClipKind, Command, TextClip, TrackTarget, apply, new_project};

    let mut cases = Vec::new();

    // Case 1: overlapping text clips auto-place on stacked tracks.
    let mut p = new_project("magnet");
    let mut c1 = Clip::new("a", Time::ZERO, Time::from_secs(3), ClipKind::Text(TextClip::new("a")));
    c1.id = ClipId::from_u128(1);
    let mut c2 = Clip::new("b", Time::ZERO, Time::from_secs(2), ClipKind::Text(TextClip::new("b")));
    c2.id = ClipId::from_u128(2);
    let id1 = c1.id;
    let id2 = c2.id;
    apply(
        &mut p,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c1], mode: Default::default() },
    )
    .unwrap();
    apply(
        &mut p,
        &Command::InsertClips {
            at: Time::from_secs(1),
            track: TrackTarget::Auto,
            clips: vec![c2],
            mode: Default::default(),
        },
    )
    .unwrap();
    let tracks: Vec<_> = p
        .timeline
        .tracks
        .iter()
        .map(|tr| {
            json!({
                "kind": tr.kind,
                "isMain": tr.is_main,
                "clips": tr.clips.iter().map(|c| json!({
                    "name": c.name,
                    "start": c.start.0,
                    "duration": c.duration.0,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    cases.push(json!({
        "name": "overlapping_text_auto_tracks",
        "magnet": true,
        "commands": [
            { "op": "insertText", "id": id1, "name": "a", "at": 0, "duration": Time::from_secs(3).0 },
            { "op": "insertText", "id": id2, "name": "b", "at": Time::from_secs(1).0, "duration": Time::from_secs(2).0 },
        ],
        "expectedTracks": tracks,
    }));

    // Case 2: non-overlapping text on same track stays packed on one track.
    let mut p2 = new_project("packed");
    let mut d1 = Clip::new("a", Time::ZERO, Time::from_secs(2), ClipKind::Text(TextClip::new("a")));
    d1.id = ClipId::from_u128(3);
    let mut d2 = Clip::new("b", Time::ZERO, Time::from_secs(2), ClipKind::Text(TextClip::new("b")));
    d2.id = ClipId::from_u128(4);
    let did1 = d1.id;
    let did2 = d2.id;
    apply(
        &mut p2,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![d1], mode: Default::default() },
    )
    .unwrap();
    apply(
        &mut p2,
        &Command::InsertClips {
            at: Time::from_secs(3),
            track: TrackTarget::Auto,
            clips: vec![d2],
            mode: Default::default(),
        },
    )
    .unwrap();
    let tracks2: Vec<_> = p2
        .timeline
        .tracks
        .iter()
        .map(|tr| {
            json!({
                "kind": tr.kind,
                "isMain": tr.is_main,
                "clips": tr.clips.iter().map(|c| json!({
                    "name": c.name,
                    "start": c.start.0,
                    "duration": c.duration.0,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    cases.push(json!({
        "name": "non_overlapping_text_same_track",
        "magnet": true,
        "commands": [
            { "op": "insertText", "id": did1, "name": "a", "at": 0, "duration": Time::from_secs(2).0 },
            { "op": "insertText", "id": did2, "name": "b", "at": Time::from_secs(3).0, "duration": Time::from_secs(2).0 },
        ],
        "expectedTracks": tracks2,
    }));

    check("placement.json", &json!({ "cases": cases }));
}

#[test]
fn speed_vectors() {
    let dur = Time::from_secs(4);
    let mut speeds = vec![Speed::constant(1.0), Speed::constant(2.5), Speed::constant(0.3)];
    speeds.extend(CURVE_PRESETS.iter().map(|n| Speed::curve(curve_preset(n).unwrap(), Some((*n).to_owned()))));
    // Unsorted and repeated points; parts of a curve, also beyond its ends.
    let p = |x, y| SpeedPoint { x, y };
    speeds.push(Speed::curve(vec![p(0.7, 5.0), p(0.2, 0.05), p(0.7, 2.0), p(0.4, 20.0)], None));
    let hero = Speed::curve(curve_preset("hero").unwrap(), None);
    speeds.push(hero.part(Time::from_secs(1), Time::from_secs(3), dur));
    speeds.push(hero.part(Time::from_secs(-1), Time::from_secs(5), dur));
    let cases: Vec<_> = speeds
        .into_iter()
        .flat_map(|speed| [(speed.clone(), false, None), (speed, true, None)])
        .chain([(Speed::constant(2.0), false, Some(Time::from_secs(7)))])
        .map(|(speed, reversed, freeze)| {
            let m =
                MediaClip { source_in: Time::from_secs(10), speed, reversed, freeze, ..MediaClip::new(MediaId::new()) };
            let at: Vec<i64> = (0..=16).map(|i| m.source_time_at(Time(dur.0 * i / 16), dur).0).collect();
            json!({ "speed": m.speed, "reversed": reversed, "freeze": freeze, "mean": m.speed.mean_rate(), "at": at })
        })
        .collect();
    check("speed.json", &json!({ "duration": dur, "sourceIn": Time::from_secs(10), "cases": cases }));
}
