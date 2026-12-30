//! Criterion benches: command apply and timeline evaluation on a 1000-clip project.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::{MediaId, Time};
use cl_model::{
    Clip, Command, MediaAsset, MediaKind, MediaStatus, ProbeInfo, Project, Track, TrackKind, apply, eval, new_project,
};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn stress(clips: usize, tracks: usize) -> Project {
    let mut p = new_project("bench");
    let a = MediaAsset {
        id: MediaId::new(),
        name: "a".into(),
        path: "/a".into(),
        rel_path: None,
        kind: MediaKind::Video,
        info: ProbeInfo {
            duration: Time::from_secs(60),
            width: 1920,
            height: 1080,
            has_video: true,
            ..Default::default()
        },
        content_hash: "h".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    };
    p.media.insert(a.id, a.clone());
    p.settings.edit.magnet = false;
    p.settings.arrange_layers = false;
    for i in 0..tracks.saturating_sub(1) {
        let _ = i;
        p.timeline.tracks.insert(0, Track::new(TrackKind::Video));
    }
    let per = clips / tracks;
    for t in &mut p.timeline.tracks {
        for k in 0..per {
            let mut c = Clip::from_media(&a, Time::from_secs(k as i64 * 3));
            c.duration = Time::from_secs(2);
            t.clips.push(c);
        }
    }
    p
}

fn bench(c: &mut Criterion) {
    let p = stress(1000, 20);
    let id = p.timeline.tracks[3].clips[10].id;
    c.bench_function("apply_set_props_1000_clips", |b| {
        b.iter_batched(
            || p.clone(),
            |mut q| {
                let r = apply(
                    &mut q,
                    &Command::SetClipProps {
                        id,
                        patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": 0.5}}}}),
                    },
                );
                black_box(r).ok();
            },
            criterion::BatchSize::LargeInput,
        );
    });
    c.bench_function("apply_move_1000_clips", |b| {
        b.iter_batched(
            || p.clone(),
            |mut q| {
                black_box(apply(
                    &mut q,
                    &Command::MoveClips {
                        ids: vec![id],
                        delta: Time::from_millis(500),
                        track: None,
                        mode: Default::default(),
                        unlinked: false,
                    },
                ))
                .ok();
            },
            criterion::BatchSize::LargeInput,
        );
    });
    c.bench_function("evaluate_frame_20_tracks", |b| b.iter(|| black_box(eval::evaluate(&p, Time::from_secs(31)))));
}

criterion_group!(benches, bench);
criterion_main!(benches);
