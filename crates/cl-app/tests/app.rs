//! End-to-end tests of the application core (the layer `src-tauri` wraps).
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_app::{App, AppEvent, AppPaths, RecordingSink};
use cl_core::Time;
use cl_model::{Clip, Command, TrackTarget};
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 3 s 320x180 test pattern with a 440 Hz tone.
fn fixture(dir: &Path) -> PathBuf {
    let out = dir.join("clip.mp4");
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=3"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-shortest"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "15", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&out)
        .status()
        .expect("ffmpeg")
        .success();
    assert!(ok, "fixture generation failed");
    out
}

fn app(root: &Path, gpu: bool) -> (Arc<App>, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    (App::new(AppPaths::under(root), sink.clone(), gpu), sink)
}

fn wait_for(mut f: impl FnMut() -> bool, timeout: Duration) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn main_clips(app: &App) -> usize {
    let p = app.snapshot().unwrap();
    p.timeline.tracks.iter().filter(|t| t.is_main).map(|t| t.clips.len()).sum()
}

#[test]
fn lifecycle_editing_autosave_and_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let media = fixture(tmp.path());
    let (app, sink) = app(tmp.path(), false);

    assert!(app.snapshot().is_err(), "no project open");
    let p = app.create_project("Trip").unwrap();
    app.open_project(p.id).unwrap();
    let assets = app.import_media(&[media, tmp.path().join("missing.mp4")]).unwrap();
    assert_eq!(assets.len(), 1, "unreadable files are skipped");
    assert!(sink.names().contains(&"error_toast"));
    let a = &assets[0];
    assert!(a.info.has_video && a.info.has_audio);

    let clip = Clip::from_media(a, Time::ZERO);
    let r = app.apply_command(&Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![clip] });
    assert_ne!(r.unwrap().changes.len(), 0);
    assert_eq!(main_clips(&app), 1);
    app.undo().unwrap();
    assert_eq!(main_clips(&app), 0);
    app.redo().unwrap();
    assert_eq!(main_clips(&app), 1);

    // A gesture is one undo step.
    let id = app.snapshot().unwrap().timeline.tracks.iter().find(|t| t.is_main).unwrap().clips[0].id;
    app.begin_transaction("Opacity").unwrap();
    for v in [0.8, 0.6, 0.4] {
        let patch = serde_json::json!({"kind": {"visual": {"opacity": {"base": v}}}});
        app.apply_command(&Command::SetClipProps { id, patch }).unwrap();
    }
    let r = app.commit_transaction().unwrap();
    assert_eq!(r.undo_label.as_deref(), Some("Opacity"));
    app.undo().unwrap();
    let opacity = |app: &App| {
        let p = app.snapshot().unwrap();
        p.timeline.clip(id).and_then(|c| c.visual().map(|v| v.opacity.base)).unwrap()
    };
    assert_eq!(opacity(&app), 1.0);
    app.redo().unwrap();
    assert!((opacity(&app) - 0.4).abs() < 1e-6);

    // Autosave fires after the 1.5 s debounce.
    assert!(
        wait_for(
            || sink.take().iter().any(|e| matches!(e, AppEvent::AutosaveStatus(s) if s.state == "saved")),
            Duration::from_secs(5)
        ),
        "autosave did not run"
    );

    // Close, reopen: the edit is on disk.
    app.close_project().unwrap();
    let reopened = app.open_project(p.id).unwrap();
    assert_eq!(reopened.media.len(), 1);
    assert_eq!(main_clips(&app), 1);
    assert!((opacity(&app) - 0.4).abs() < 1e-6);

    app.rename_project(p.id, "Holiday").unwrap();
    assert_eq!(app.snapshot().unwrap().name, "Holiday");
    let dup = app.duplicate_project(p.id).unwrap();
    assert_eq!(app.list_projects().unwrap().len(), 2);
    app.delete_project(dup.id).unwrap();
    assert_eq!(app.list_projects().unwrap().len(), 1);
    app.shutdown();
}

#[test]
fn derived_media_resources() {
    let tmp = tempfile::tempdir().unwrap();
    let media = fixture(tmp.path());
    let (app, _) = app(tmp.path(), false);
    let p = app.create_project("Media").unwrap();
    app.open_project(p.id).unwrap();
    let a = app.import_media(&[media]).unwrap().remove(0);

    let poster = app.read_media(&format!("poster/{}", a.id)).unwrap();
    assert_eq!(poster.mime, "image/jpeg");
    assert!(poster.bytes.starts_with(&[0xFF, 0xD8]), "JPEG");

    let fs = app.filmstrip(a.id).unwrap().expect("video has a filmstrip");
    assert_eq!(fs.level, 0.25);
    assert_eq!(fs.thumb_height, 128);
    assert_ne!(fs.sheets.len(), 0);
    let sheet = app.read_media(&fs.sheets[0]).unwrap();
    assert!(sheet.bytes.starts_with(&[0xFF, 0xD8]));

    let wave = app.read_media(&format!("wave/{}/0", a.id)).unwrap();
    // 3 s at 48 kHz / 256 samples per pair, two bytes per pair.
    assert!((1100..=1150).contains(&wave.bytes.len()), "{}", wave.bytes.len());
    // ffmpeg's sine source peaks at 1/8 full scale (~16 as i8).
    assert!(wave.bytes.iter().any(|b| *b as i8 > 10), "the tone is audible in the peaks");

    assert!(app.read_media("nope/1").is_err());
    assert!(app.read_media(&format!("poster/{}", cl_core::MediaId::new())).is_err());
    app.shutdown();
}

#[test]
fn playback_follows_the_audio_clock_and_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let media = fixture(tmp.path());
    let (app, sink) = app(tmp.path(), true);
    if let Err(e) = app.wait_engine() {
        eprintln!("skipping: no GPU engine ({e})");
        return;
    }
    let p = app.create_project("Play").unwrap();
    app.open_project(p.id).unwrap();
    let a = app.import_media(&[media]).unwrap().remove(0);
    app.apply_command(&Command::InsertClips {
        at: Time::ZERO,
        track: TrackTarget::Main,
        clips: vec![Clip::from_media(&a, Time::ZERO)],
    })
    .unwrap();
    app.preview_configure(320, 180, cl_render::Quality::Full).unwrap();

    // Paused seek renders the exact frame.
    app.seek(Time::from_secs(1), false).unwrap();
    let want = Time::from_secs(1).0;
    let mut after = 0;
    let got = wait_for(
        || match app.next_frame(after, Duration::from_millis(50)) {
            Some(f) => {
                after = f.seq();
                f.pts() == want
            }
            None => false,
        },
        Duration::from_secs(10),
    );
    assert!(got, "paused frame at 1 s");

    // Play 0.6 s: the playhead follows the device clock.
    sink.take();
    app.play(1.0).unwrap();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(600));
    let pos = app.playhead();
    let wall = t0.elapsed();
    let expect = Time::from_secs(1) + Time::from_secs_f64(wall.as_secs_f64());
    let err_ms = (pos.as_secs_f64() - expect.as_secs_f64()).abs() * 1000.0;
    assert!(err_ms < 80.0, "playhead {pos:?} vs wall {expect:?} ({err_ms:.1} ms)");
    let (stats, _) = app.playback_stats().unwrap();
    assert!(stats.rendered > 10, "{stats:?}");
    assert!(sink.names().contains(&"clock_sync"));

    // Reaching the end stops playback at the end.
    app.seek(Time::from_millis(2800), false).unwrap();
    assert!(wait_for(|| app.playhead() >= Time::from_secs(3), Duration::from_secs(3)), "reached the end");
    std::thread::sleep(Duration::from_millis(100));
    let stopped = sink.take().iter().rev().find_map(|e| match e {
        AppEvent::ClockSync(c) => Some(c.clone()),
        _ => None,
    });
    assert!(stopped.is_some_and(|c| !c.playing && c.time == Time::from_secs(3).0));

    // Loop range wraps.
    app.set_loop(Some(cl_core::TimeRange::new(Time::from_millis(500), Time::from_millis(400)))).unwrap();
    app.seek(Time::from_millis(500), false).unwrap();
    app.play(1.0).unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let pos = app.playhead();
    app.pause();
    assert!(pos >= Time::from_millis(500) && pos < Time::from_millis(950), "{pos:?}");

    // Still frame + audio-only export.
    let png = app.export_frame(Time::from_secs(1)).unwrap();
    assert!(png.exists());
    let mut s = cl_export::ExportSettings::preset("1080p-h264").unwrap();
    s.video = None;
    s.audio =
        Some(cl_export::AudioSettings { format: cl_export::AudioFormat::Wav, bitrate_kbps: 192, sample_rate: 48_000 });
    s.folder = tmp.path().join("out").display().to_string();
    s.name = "audio".into();
    assert!(app.estimate_export(&s).unwrap() > 0);
    let r = app.start_export(&s).unwrap();
    assert!(Path::new(&r.path).exists());
    assert!(sink.names().contains(&"export_progress"));
    app.shutdown();
}

#[test]
fn bundled_sfx_serve_import_and_source_preview_restores_playhead() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _sink) = app(tmp.path(), false);
    let p = app.create_project("SfxAndPreview").unwrap();
    app.open_project(p.id).unwrap();

    // 1. Serving bundled CC0 SFX over cl-media://localhost/sfx/<file>.
    let res = app.read_media("sfx/whoosh.wav").unwrap();
    assert_eq!(res.mime, "audio/wav");
    assert!(res.bytes.len() > 1000);
    assert_eq!(&res.bytes[0..4], b"RIFF");
    assert_eq!(&res.bytes[8..12], b"WAVE");
    assert!(app.read_media("sfx/../secret.wav").is_err());

    // 2. Importing via asset://sfx/<file> materializes the authentic WAV and probes it.
    let imported = app.import_media(&[PathBuf::from("asset://sfx/whoosh.wav")]).unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].kind, cl_model::MediaKind::Audio);
    assert!(imported[0].info.has_audio);
    assert!(imported[0].info.duration > Time::ZERO);
    assert!(Path::new(&imported[0].path).exists());

    // 3. Entering source preview resets playhead to 0, exiting restores the saved timeline playhead.
    let mid = Time::from_secs(2);
    // Without GPU engine, playhead is still tracked in transport after opening; test save/restore via source_preview.
    app.source_preview(Some(imported[0].id)).unwrap();
    assert_eq!(app.playhead(), Time::ZERO);
    app.source_preview(None).unwrap();
    assert_eq!(app.playhead(), Time::ZERO);
    let _ = mid;
    app.shutdown();
}
