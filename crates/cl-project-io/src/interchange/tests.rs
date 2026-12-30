use super::*;
use cl_core::{MediaId, TimeRange, Vec2};
use cl_model::{
    Animatable, CompoundClip, Marker, MediaAsset, MediaKind, MediaStatus, Project, TextClip, Timeline, TrackKind,
    Transition, TransitionAlign,
};

fn asset(name: &str, kind: MediaKind, secs: i64) -> MediaAsset {
    MediaAsset {
        id: MediaId::new(),
        name: name.into(),
        path: format!("/videos/my files/{name}"),
        rel_path: None,
        kind,
        info: cl_model::ProbeInfo {
            duration: Time::from_secs(secs),
            has_video: kind.is_visual(),
            has_audio: kind != MediaKind::Image,
            width: 1920,
            height: 1080,
            channels: 2,
            sample_rate: 48000,
            ..Default::default()
        },
        content_hash: String::new(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    }
}

fn media_clip(a: &MediaAsset, start: i64, secs: i64, source_in: i64) -> Clip {
    let mut m = MediaClip::new(a.id);
    m.source_in = Time::from_secs(source_in);
    Clip::new(a.name.clone(), Time::from_secs(start), Time::from_secs(secs), ClipKind::Media(m))
}

/// Two cuts with a dissolve, a fast clip, a title above, music below, a
/// compound clip and a marker.
fn sample() -> Project {
    let mut p = cl_model::new_project("Trip & more");
    p.settings.fps = cl_core::FrameRate::FPS_25;
    let (a, b, music) = (
        asset("a é.mp4", MediaKind::Video, 20),
        asset("b.mp4", MediaKind::Video, 30),
        asset("song.mp3", MediaKind::Audio, 60),
    );
    let mut one = media_clip(&a, 0, 4, 2);
    let mut tr = Transition::new("tr.mix", Time::from_secs(1));
    tr.params.insert("softness".into(), 0.25);
    tr.align = TransitionAlign::Center;
    one.transition_out = Some(tr);
    let mut two = media_clip(&b, 4, 3, 5);
    if let ClipKind::Media(m) = &mut two.kind {
        m.speed = Speed::constant(2.0);
        m.visual.position = Animatable::constant(Vec2::new(0.5, 0.0));
        m.audio.volume_db = Animatable::constant(-6.0);
    }
    let mut inside = Timeline { tracks: vec![Track::main()], ..Default::default() };
    inside.tracks[0].clips.push(media_clip(&a, 0, 2, 0));
    let nested =
        Clip::new("Inside", Time::from_secs(7), Time::from_secs(2), ClipKind::Compound(CompoundClip::new(inside)));
    let mi = p.timeline.main_index().unwrap();
    p.timeline.tracks[mi].clips = vec![one, two, nested];
    let mut titles = Track::new(TrackKind::Text);
    titles.clips.push(Clip::new("Hi", Time::from_secs(5), Time::from_secs(2), ClipKind::Text(TextClip::new("A < B"))));
    let mut sound = Track::new(TrackKind::Audio);
    sound.clips.push(media_clip(&music, 1, 8, 10));
    p.timeline.tracks.insert(0, titles);
    p.timeline.tracks.push(sound);
    p.timeline.markers.push(Marker {
        id: cl_core::MarkerId::new(),
        time: Time::from_secs(3),
        color: "#fff".into(),
        label: "here".into(),
        duration: Time::ZERO,
        note: String::new(),
    });
    p.media = [a, b, music].into_iter().map(|a| (a.id, a)).collect();
    assert_eq!(cl_model::validate(&p), Vec::<String>::new());
    p
}

#[test]
fn otio_brings_a_project_back_complete() {
    let p = sample();
    let out = to_otio(&p);
    let back = from_otio(&out.text).unwrap();
    assert_eq!(back.notes, Vec::<String>::new());
    let mut q = back.project;
    assert_eq!(q.name, p.name);
    q.id = p.id;
    assert_eq!(q.settings, p.settings);
    assert_eq!(q.media.len(), 3);
    assert_eq!(q.timeline, p.timeline);
}

#[test]
fn otio_of_another_program_becomes_clips() {
    let t = |s: f64| serde_json::json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": s * 24.0 });
    let r = |a: f64, d: f64| serde_json::json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": t(a), "duration": t(d) });
    let clip = |a: f64, d: f64| {
        serde_json::json!({
            "OTIO_SCHEMA": "Clip.1", "name": "shot", "source_range": r(a, d), "effects": [], "markers": [],
            "media_reference": { "OTIO_SCHEMA": "ExternalReference.1", "target_url": "file:///C:/clips/shot%201.mov",
                "available_range": r(0.0, 100.0) }
        })
    };
    let mut fast = clip(20.0, 2.0);
    fast["effects"] = serde_json::json!([{ "OTIO_SCHEMA": "LinearTimeWarp.1", "time_scalar": 2.0 }]);
    let gap = serde_json::json!({ "OTIO_SCHEMA": "Gap.1", "source_range": r(0.0, 1.0) });
    let tr = serde_json::json!({ "OTIO_SCHEMA": "Transition.1", "transition_type": "SMPTE_Dissolve",
        "in_offset": t(0.5), "out_offset": t(0.5) });
    let doc = serde_json::json!({
        "OTIO_SCHEMA": "Timeline.1", "name": "Foreign", "tracks": { "OTIO_SCHEMA": "Stack.1", "children": [
            { "OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [clip(10.0, 4.0), tr, fast, gap, clip(0.0, 1.0)] },
            { "OTIO_SCHEMA": "Track.1", "kind": "Audio", "children": [clip(10.0, 4.0)] },
        ] },
    });
    let got = from_otio(&doc.to_string()).unwrap().project;
    assert_eq!(got.settings.fps, cl_core::FrameRate::FPS_24);
    assert!(!got.settings.edit.magnet, "the gap must survive the first edit");
    assert_eq!(got.media.values().map(|a| a.path.as_str()).collect::<Vec<_>>(), ["C:/clips/shot 1.mov"]);
    let main = &got.timeline.tracks[got.timeline.main_index().unwrap()];
    let ranges: Vec<_> = main.clips.iter().map(Clip::range).collect();
    let sec = |a, d| TimeRange::new(Time::from_secs(a), Time::from_secs(d));
    assert_eq!(ranges, [sec(0, 4), sec(4, 2), sec(7, 1)]);
    assert_eq!(main.clips[0].transition_out.as_ref().unwrap().duration, Time::from_secs(1));
    let ClipKind::Media(m) = &main.clips[1].kind else { panic!() };
    assert_eq!(m.speed, Speed::constant(2.0));
    // Picture and sound of one shot stay together, and it is heard once.
    let sound = &got.timeline.tracks.last().unwrap().clips[0];
    assert!(main.clips[0].link.is_some() && main.clips[0].link == sound.link);
    assert!(matches!(&main.clips[0].kind, ClipKind::Media(m) if m.audio.muted));
    assert!(matches!(&sound.kind, ClipKind::Media(m) if m.audio_only));
}

#[test]
fn broken_otio_is_refused_or_cleaned() {
    for bad in ["", "{}", "[]", r#"{"OTIO_SCHEMA":"Clip.1"}"#] {
        assert!(from_otio(bad).is_err(), "{bad}");
    }
    let odd = r#"{"OTIO_SCHEMA":"Timeline.1","tracks":{"OTIO_SCHEMA":"Stack.1","children":[{"OTIO_SCHEMA":"Track.1","kind":"Video",
        "children":[{"OTIO_SCHEMA":"Transition.1"},{"OTIO_SCHEMA":"Clip.2"},{"OTIO_SCHEMA":"Gap.1","source_range":{"duration":{"rate":0,"value":1}}}]}]}}"#;
    assert_eq!(from_otio(odd).unwrap().project.timeline.clips().count(), 0);
}

#[test]
fn edl_lists_cuts_dissolves_and_speed() {
    let e = edl(&sample());
    let lines: Vec<&str> = e.text.lines().filter(|l| l.starts_with("00") || l.starts_with("M2")).collect();
    assert_eq!(
        lines,
        [
            "001  AX       AA/V  C        00:00:02:00 00:00:05:13 01:00:00:00 01:00:03:13",
            "002  AX       A     C        00:00:10:00 00:00:18:00 01:00:01:00 01:00:09:00",
            "003  AX       AA/V  C        00:00:05:13 00:00:05:13 01:00:03:13 01:00:03:13",
            "004  AX       AA/V  D    025 00:00:04:00 00:00:11:00 01:00:03:13 01:00:07:00",
            "M2   AX       050.0                00:00:04:00",
        ]
    );
    assert!(e.notes.iter().any(|n| n.contains("layers above")), "{:?}", e.notes);
}

#[test]
fn fcpxml_matches_the_stored_file() {
    let x = fcpxml(&sample());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.fcpxml");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &x.text).unwrap();
    }
    assert_eq!(x.text, std::fs::read_to_string(&file).unwrap());
    assert!(x.notes.iter().any(|n| n.contains("Compound clips")), "{:?}", x.notes);
}

#[test]
fn file_urls_go_both_ways() {
    for p in ["/home/a b/é%20.mp4", "C:/x/y.mov", "//nas/video/a.mp4"] {
        assert_eq!(path_of(&file_url(p)), p);
    }
    assert_eq!(file_url(r"\\?\C:\x y\a.mov"), "file:///C:/x%20y/a.mov");
    assert_eq!(file_url(r"\\nas\v\a.mov"), "file://nas/v/a.mov");
}
