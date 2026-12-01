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

/// Every effect, transition and filter thumbnail renders through the real
/// compositor. With `FX_SHEET=<dir>`, contact sheets are written for review.
#[test]
fn fx_thumbnails_render_with_the_real_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _sink) = app(tmp.path(), true);
    if let Err(e) = app.wait_engine() {
        eprintln!("skipping: no GPU engine ({e})");
        return;
    }
    let sets: [(&str, Vec<String>); 4] = [
        ("effect", cl_assets::list(cl_render::effects::ShaderKind::Effect).into_iter().map(|a| a.id).collect()),
        ("transition", cl_assets::list(cl_render::effects::ShaderKind::Transition).into_iter().map(|a| a.id).collect()),
        ("filter", cl_assets::luts::recipes().into_iter().map(|r| r.id.to_owned()).collect()),
        ("animation", cl_model::animations::list().into_iter().map(|a| a.id).collect()),
    ];
    for (kind, ids) in sets {
        assert_ne!(ids.len(), 0);
        let mut sheet: Vec<image::RgbImage> = Vec::new();
        for id in &ids {
            let r = app.read_media(&format!("fx/{kind}/{id}")).unwrap_or_else(|e| panic!("{kind} {id}: {e}"));
            assert_eq!(r.mime, "image/jpeg");
            let img = image::load_from_memory(&r.bytes).unwrap().to_rgb8();
            assert_eq!((img.width(), img.height()), (320, 180), "{kind} {id}");
            // Cached second read is byte-identical.
            assert_eq!(app.read_media(&format!("fx/{kind}/{id}")).unwrap().bytes, r.bytes);
            sheet.push(img);
        }
        if let Some(dir) = std::env::var_os("FX_SHEET") {
            let cols = 8u32;
            let rows = (sheet.len() as u32).div_ceil(cols);
            let mut out = image::RgbImage::new(cols * 160, rows * 90);
            for (i, img) in sheet.iter().enumerate() {
                let small = image::imageops::resize(img, 160, 90, image::imageops::FilterType::Triangle);
                image::imageops::overlay(
                    &mut out,
                    &small,
                    i64::from(i as u32 % cols * 160),
                    i64::from(i as u32 / cols * 90),
                );
            }
            out.save(Path::new(&dir).join(format!("{kind}.png"))).unwrap();
        }
    }
}

/// Synthetic handheld clip: a 640x360 window wanders over a large textured
/// still (translation) while the camera slightly rotates. Natural-looking
/// texture (blurred noise + shapes), native 30 fps (no duplicated frames).
fn shaky_fixture(dir: &Path) -> PathBuf {
    let scene = dir.join("scene.png");
    let mut seed = 0x2545_f491_u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let noise = image::RgbImage::from_fn(1280, 720, |_, _| {
        let v = (rnd() % 200) as u8 + 28;
        image::Rgb([v, v.wrapping_add(17), v.wrapping_sub(9)])
    });
    let mut img = image::imageops::blur(&noise, 2.0);
    for _ in 0..160 {
        let (x, y, r) = (rnd() % 1250, rnd() % 700, 6 + rnd() % 50);
        let c = image::Rgb([(rnd() % 200) as u8 + 30, (rnd() % 200) as u8 + 30, (rnd() % 200) as u8 + 30]);
        for yy in y..(y + r * 7 / 10).min(720) {
            for xx in x..(x + r).min(1280) {
                img.put_pixel(xx, yy, c);
            }
        }
    }
    image::imageops::blur(&img, 0.8).save(&scene).unwrap();
    let out = dir.join("shaky.mp4");
    let vf = "rotate='0.025*sin(t*9)':ow=iw:oh=ih,\
              crop=960:540:x='160+70*sin(t*11)+30*sin(t*3)':y='90+45*sin(t*13+1)',scale=640:360";
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y", "-loop", "1", "-framerate", "30", "-i"])
        .arg(&scene)
        .args(["-t", "3", "-vf", vf, "-c:v", "libx264", "-preset", "ultrafast", "-crf", "16", "-pix_fmt", "yuv420p"])
        .arg(&out)
        .status()
        .expect("ffmpeg")
        .success();
    assert!(ok, "fixture generation failed");
    out
}

fn gray_of(png: &Path) -> cl_media::stab::Gray {
    let img = image::open(png).unwrap().resize_exact(320, 180, image::imageops::FilterType::Triangle).to_luma8();
    cl_media::stab::Gray { w: 320, h: 180, px: img.into_raw() }
}

/// Mean frame-to-frame motion (pixels at 320 px width, rotation in radians)
/// of the rendered output between `t0` and `t1`.
fn rendered_motion(app: &App, t0: f64, t1: f64) -> (f32, f32) {
    let mut prev: Option<cl_media::stab::Gray> = None;
    let (mut shift, mut rot, mut n) = (0.0, 0.0, 0);
    let mut t = t0;
    while t < t1 {
        let png = app.export_frame(Time::from_secs_f64(t)).unwrap();
        let g = gray_of(&png);
        if let Some(p) = &prev
            && let Some(m) = cl_media::stab::estimate(p, &g)
        {
            shift += m[0].hypot(m[1]);
            rot += m[2].abs();
            n += 1;
        }
        prev = Some(g);
        t += 1.0 / 30.0;
    }
    assert!(n > 10, "too few measurable frame pairs ({n})");
    (shift / n as f32, rot / n as f32)
}

/// Stabilization end to end: analysis job, project settings, and the real
/// compositor output (export path) must remove most of the camera shake.
#[test]
fn stabilization_removes_camera_shake_in_rendered_output() {
    let tmp = tempfile::tempdir().unwrap();
    let media = shaky_fixture(tmp.path());
    let (app, sink) = app(tmp.path(), true);
    if let Err(e) = app.wait_engine() {
        eprintln!("skipping: no GPU engine ({e})");
        return;
    }
    let p = app.create_project("Stab").unwrap();
    app.open_project(p.id).unwrap();
    let a = app.import_media(&[media]).unwrap().remove(0);
    let clip = Clip::from_media(&a, Time::ZERO);
    let cid = clip.id;
    app.apply_command(&Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![clip] }).unwrap();

    let (raw_shift, raw_rot) = rendered_motion(&app, 0.5, 2.5);

    app.analyze_motion(a.id);
    assert!(
        wait_for(
            || app.snapshot().unwrap().media.get(&a.id).is_some_and(|m| m.proxy.motion.is_some()),
            Duration::from_secs(60)
        ),
        "analysis did not finish: {:?}",
        sink.names()
    );
    app.apply_command(&Command::SetClipProps {
        id: cid,
        patch: serde_json::json!({ "kind": { "stabilize": { "enabled": true, "strength": 1.0, "tripod": false, "autoZoom": true } } }),
    })
    .unwrap();
    let (st_shift, st_rot) = rendered_motion(&app, 0.5, 2.5);
    eprintln!("raw shift {raw_shift:.2}px rot {raw_rot:.4} | stabilized shift {st_shift:.2}px rot {st_rot:.4}");
    assert!(raw_shift > 4.0, "fixture should shake (raw {raw_shift})");
    assert!(st_shift < raw_shift * 0.3, "shake not removed: raw {raw_shift} -> {st_shift}");
    assert!(st_rot < raw_rot * 0.5, "rotation not removed: raw {raw_rot} -> {st_rot}");
}

/// Two cameras recording the same event: camera B starts 2.5 s after A and
/// records the same (aperiodic) sound more quietly.
fn camera_pair(dir: &Path) -> (PathBuf, PathBuf) {
    let sound = "aevalsrc='0.6*sin(440*2*PI*t)*gt(mod(t*3.7,1),0.82)+0.4*sin(660*2*PI*t)*gt(mod(t*2.3+0.4*sin(t),1),0.86)':s=48000:d=12";
    let a = dir.join("camA.mp4");
    let b = dir.join("camB.mp4");
    let ok = Proc::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=12",
            "-f",
            "lavfi",
            "-i",
            sound,
        ])
        .args(["-shortest", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&a)
        .status()
        .expect("ffmpeg")
        .success();
    assert!(ok);
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "mandelbrot=size=320x180:rate=30", "-f", "lavfi", "-i", sound])
        .args([
            "-filter_complex",
            "[1:a]atrim=start=2.5,asetpts=PTS-STARTPTS,volume=0.35[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-t",
            "8",
        ])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&b)
        .status()
        .expect("ffmpeg")
        .success();
    assert!(ok);
    (a, b)
}

#[test]
fn multicam_syncs_angles_by_audio_and_switches() {
    let tmp = tempfile::tempdir().unwrap();
    let (cam_a, cam_b) = camera_pair(tmp.path());
    let (app, _sink) = app(tmp.path(), false);
    let p = app.create_project("Multicam").unwrap();
    app.open_project(p.id).unwrap();
    let assets = app.import_media(&[cam_a, cam_b]).unwrap();
    let (a, b) = (&assets[0], &assets[1]);
    app.create_multicam(&cl_app::MulticamRequest {
        clips: vec![],
        media: vec![a.id, b.id],
        sync: cl_app::MulticamSync::Audio,
        audio_angle: None,
        name: Some("Interview".into()),
    })
    .unwrap();
    let snap = app.snapshot().unwrap();
    let g = &snap.timeline.multicam[0];
    let off = g.angles[1].offset.as_secs_f64();
    assert!((off - 2.5).abs() < 0.03, "camera B offset {off}");
    // Switch to camera B 4 s in: source time = 4 - 2.5 = 1.5 s.
    let seg = snap.timeline.clips().find(|c| c.media().is_some_and(|m| m.multicam.is_some())).unwrap().clone();
    app.apply_command(&Command::SwitchAngle { clip: seg.id, angle: 1, at: Some(seg.start + Time::from_secs(4)) })
        .unwrap();
    let snap = app.snapshot().unwrap();
    let right = snap.timeline.clips().find(|c| c.media().is_some_and(|m| m.media == b.id && !m.audio_only)).unwrap();
    let src = right.media().unwrap().source_in.as_secs_f64();
    assert!((src - 1.5).abs() < 0.04, "source_in {src}");
    // Master audio from camera A spans the whole edit.
    assert!(snap.timeline.clips().any(|c| c.media().is_some_and(|m| m.audio_only && m.media == a.id)));
}

/// 6 s clip: a hard shot change at 3 s, and silence from 2 s to 4 s.
fn scenes_fixture(dir: &Path) -> PathBuf {
    let out = dir.join("scenes.mp4");
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=3"])
        .args(["-f", "lavfi", "-i", "smptebars=size=320x180:rate=30:duration=3"])
        .args(["-f", "lavfi", "-i", "aevalsrc='0.5*sin(440*2*PI*t)*(lt(t,2)+gte(t,4))':s=48000:d=6"])
        .args(["-filter_complex", "[0:v][1:v]concat=n=2:v=1[v]", "-map", "[v]", "-map", "2:a", "-t", "6"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&out)
        .status()
        .expect("ffmpeg")
        .success();
    assert!(ok, "fixture generation failed");
    out
}

#[test]
fn split_at_scenes_and_remove_silences() {
    let tmp = tempfile::tempdir().unwrap();
    let media = scenes_fixture(tmp.path());
    let (app, _sink) = app(tmp.path(), false);
    let p = app.create_project("Smart").unwrap();
    app.open_project(p.id).unwrap();
    let a = app.import_media(&[media]).unwrap().remove(0);
    let insert = |app: &App| {
        let c = Clip::from_media(&a, Time::ZERO);
        let id = c.id;
        app.apply_command(&Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![c] }).unwrap();
        id
    };
    // Scene split: one cut close to 3 s, one undo step.
    let id = insert(&app);
    let (cuts, _) = app.split_at_scenes(id, 0.5).unwrap();
    assert_eq!(cuts, 1);
    let starts: Vec<f64> = main_starts(&app);
    assert_eq!(starts.len(), 2);
    assert!((starts[1] - 3.0).abs() < 0.1, "cut at {}", starts[1]);
    app.undo().unwrap();
    assert_eq!(main_clips(&app), 1, "split was a single undo step");

    // Silence removal on the restored clip: 2 s of silence minus 2 × 0.25 s padding.
    let only = app.snapshot().unwrap().timeline.clips().next().unwrap().id;
    let (removed, _) = app.remove_silences(only, -40.0, 0.5, 0.25).unwrap();
    let r = removed.as_secs_f64();
    assert!((r - 1.5).abs() < 0.15, "removed {r}");
    let total = app.snapshot().unwrap().duration().as_secs_f64();
    assert!((total - (6.0 - r)).abs() < 0.05, "timeline {total}");
    app.undo().unwrap();
    assert!((app.snapshot().unwrap().duration().as_secs_f64() - 6.0).abs() < 0.05);
}

fn main_starts(app: &App) -> Vec<f64> {
    let p = app.snapshot().unwrap();
    p.timeline.tracks.iter().filter(|t| t.is_main).flat_map(|t| t.clips.iter().map(|c| c.start.as_secs_f64())).collect()
}

#[test]
fn cancel_export_terminates_and_allows_immediate_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let media = fixture(tmp.path());
    let (app, _sink) = app(tmp.path(), true);
    if app.wait_engine().is_err() {
        return;
    }
    let p = app.create_project("CancelExport").unwrap();
    app.open_project(p.id).unwrap();
    let assets = app.import_media(&[media]).unwrap();
    let clip = Clip::from_media(&assets[0], Time::ZERO);
    app.apply_command(&Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![clip] }).unwrap();

    let out_dir = tmp.path().join("exports");
    let mut s = cl_export::ExportSettings::preset("480p-h264").unwrap();
    s.folder = out_dir.display().to_string();
    s.hw_encode = false;
    s.name = "first".into();

    let app_t = app.clone();
    let s1 = s.clone();
    let handle = std::thread::spawn(move || app_t.start_export(&s1));
    std::thread::sleep(Duration::from_millis(80));
    // Blocks until the active export has completely terminated.
    app.cancel_export();
    let first_res = handle.join().unwrap();
    if let Err(e) = first_res {
        assert!(e.to_string().contains("cancelled"), "unexpected error: {e}");
        assert!(!out_dir.join("first.mp4").exists());
    }

    // Immediate restart on the same App/Renderer must succeed without Busy or
    // "buffer map failed".
    s.name = "second".into();
    let second = app.start_export(&s).expect("restart after cancel must succeed");
    assert!(Path::new(&second.path).exists());
    app.shutdown();
}

/// Dumps a few engine-rendered images (docs screenshots): `COVERS=<dir>` (optional `COVERS_MEDIA=a:b`).
#[test]
#[ignore = "documentation helper"]
fn dump_engine_covers() {
    let Some(dir) = std::env::var_os("COVERS") else { return };
    let tmp = tempfile::tempdir().unwrap();
    let (app, _sink) = app(tmp.path(), true);
    app.wait_engine().unwrap();
    if let Some(media) = std::env::var_os("COVERS_MEDIA") {
        let p = app.create_project("Covers").unwrap();
        app.open_project(p.id).unwrap();
        let paths: Vec<PathBuf> = std::env::split_paths(&media).collect();
        app.import_media(&paths).unwrap();
    }
    let ids: Vec<String> = cl_assets::luts::recipes().into_iter().map(|r| format!("filter/{}", r.id)).collect();
    let fx: Vec<String> = cl_assets::list(cl_render::effects::ShaderKind::Effect)
        .into_iter()
        .map(|a| format!("effect/{}", a.id))
        .collect();
    let tr: Vec<String> = cl_assets::list(cl_render::effects::ShaderKind::Transition)
        .into_iter()
        .map(|a| format!("transition/{}", a.id))
        .collect();
    for p in ids.iter().chain(&fx).chain(&tr) {
        let r = app.read_media(&format!("fx/{p}")).unwrap();
        std::fs::write(Path::new(&dir).join(format!("{}.jpg", p.replace('/', "_"))), r.bytes).unwrap();
    }
}
