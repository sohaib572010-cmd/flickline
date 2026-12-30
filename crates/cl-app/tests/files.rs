//! Import, proxies, missing files, the cache, packages, backups, templates
//! and exports beside editing.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_app::{App, AppEvent, AppPaths, ExportJobState, PackageOptions, RecordingSink, StillOptions};
use cl_core::{FrameRate, Time, TimeRange};
use cl_model::{Clip, ClipKind, Command, MediaStatus, ProxyUse, TrackTarget};
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn app(root: &Path, gpu: bool) -> (Arc<App>, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    (App::new(AppPaths::under(root), sink.clone(), gpu), sink)
}

fn video(path: &Path, secs: u32, size: &str) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size={size}:rate=25:duration={secs}")])
        .args(["-f", "lavfi", "-i", &format!("sine=frequency=440:duration={secs}")])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25", "-bf", "2", "-pix_fmt", "yuv420p"])
        .arg(path)
        .status()
        .unwrap();
    assert!(ok.success());
    path.to_path_buf()
}

fn png(path: &Path, shade: u8, alpha: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(64, 36, image::Rgba([shade, 0, 0, alpha])).save(path).unwrap();
}

fn wait_for(mut f: impl FnMut() -> bool, secs: u64) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn open(app: &App, name: &str) -> cl_model::Project {
    let p = app.create_project(name).unwrap();
    app.open_project(p.id).unwrap()
}

fn insert(app: &App, clip: Clip) {
    app.apply_command(&Command::InsertClips {
        at: clip.start,
        track: TrackTarget::Auto,
        clips: vec![clip],
        mode: Default::default(),
    })
    .unwrap();
}

/// 200 videos in nested folders: never more than four probes at once, folders
/// become bins, junk is left out.
#[cfg(unix)]
#[test]
fn import_of_a_big_folder() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let one = video(&tmp.path().join("one.mp4"), 1, "64x36");
    let dir = tmp.path().join("Trip");
    for i in 0..200 {
        let to = dir.join(if i % 2 == 0 { "Day 1" } else { "Day 1/Beach" }).join(format!("{i:03}.mp4"));
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&one, to).unwrap();
    }
    std::fs::write(dir.join("notes.txt"), "no media").unwrap();
    // A stand-in that writes down how many of it run.
    let log = tmp.path().join("log");
    let probe = tmp.path().join("ffprobe.sh");
    let script = format!("#!/bin/sh\necho + >> '{0}'\nffprobe \"$@\"\nr=$?\necho - >> '{0}'\nexit $r\n", log.display());
    std::fs::write(&probe, script).unwrap();
    std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: nextest runs each test in its own process and no thread runs yet.
    unsafe { std::env::set_var("FLICKLINE_FFPROBE", &probe) };

    let (app, sink) = app(tmp.path(), false);
    open(&app, "Big");
    let assets = app.import_media(&[dir]).unwrap();
    assert_eq!(assets.len(), 200);
    let (mut now, mut most) = (0, 0);
    for l in std::fs::read_to_string(&log).unwrap().lines() {
        now += if l == "+" { 1 } else { -1 };
        most = most.max(now);
    }
    assert!((1..=4).contains(&most), "{most} probes at once");
    let p = app.snapshot().unwrap();
    let names: Vec<_> = p.bins.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Trip", "Day 1", "Beach"]);
    assert_eq!(p.bins[2].parent.as_deref(), Some(p.bins[1].id.as_str()));
    assert_eq!(p.media.values().filter(|a| a.bin.as_deref() == Some(p.bins[2].id.as_str())).count(), 100);
    let progress = sink.take().into_iter().filter(|e| matches!(e, AppEvent::JobProgress(j) if j.kind == "import"));
    assert!(progress.count() > 50);
    app.shutdown();
}

#[test]
fn a_proxy_can_be_cancelled_and_follows_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let src = video(&tmp.path().join("long.mp4"), 120, "1280x720");
    let (app, sink) = app(tmp.path(), false);
    open(&app, "Proxy");
    let a = app.import_media(&[src]).unwrap().remove(0);
    let proxy = |app: &App| app.snapshot().unwrap().media[&a.id].proxy.path.clone();
    app.generate_proxy(a.id);
    let job = format!("proxy-{}", a.id);
    std::thread::sleep(Duration::from_millis(300));
    let t0 = Instant::now();
    app.cancel_job(&job);
    let over = |sink: &RecordingSink, end: f32| {
        sink.take().iter().any(|e| matches!(e, AppEvent::JobProgress(j) if j.job_id == job && j.progress == end))
    };
    assert!(wait_for(|| over(&sink, -1.0), 5), "the job ends");
    assert!(t0.elapsed() < Duration::from_secs(1), "and soon: {:?}", t0.elapsed());
    assert!(proxy(&app).is_none());
    assert_eq!(std::fs::read_dir(tmp.path().join("cache/proxies")).unwrap().count(), 0);

    // "Always" makes them; a proxy whose file is gone is forgotten and made again.
    let mut settings = app.snapshot().unwrap().settings.clone();
    settings.proxies = ProxyUse::Always;
    app.apply_command(&Command::SetProjectSettings { settings }).unwrap();
    app.ensure_proxies().unwrap();
    assert!(wait_for(|| proxy(&app).is_some(), 60));
    std::fs::remove_file(proxy(&app).unwrap()).unwrap();
    app.ensure_proxies().unwrap();
    assert!(proxy(&app).is_none());
    assert!(wait_for(|| proxy(&app).is_some_and(|p| Path::new(&p).exists()), 60));

    // Emptying the cache leaves what the open project uses.
    let other = tmp.path().join("cache/proxies/other.cljpg");
    std::fs::write(&other, vec![0; 2 << 20]).unwrap();
    assert!(app.clear_cache().unwrap() >= 2 << 20);
    assert!(!other.exists() && Path::new(&proxy(&app).unwrap()).exists());

    // Over the limit, the oldest goes first.
    let mut s = app.settings().unwrap();
    s.performance.cache_limit_mb = (app.cache_size_bytes() >> 20) as u32 + 3;
    app.set_settings(s).unwrap();
    let old = tmp.path().join("cache/proxies/old.cljpg");
    for f in [&old, &other] {
        std::fs::write(f, vec![0; 2 << 20]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    app.trim_cache().unwrap();
    assert!(!old.exists() && other.exists());
    app.shutdown();
}

#[test]
fn missing_files_are_noticed_both_ways() {
    let tmp = tempfile::tempdir().unwrap();
    let src = video(&tmp.path().join("a.mp4"), 1, "64x36");
    let (app, _) = app(tmp.path(), false);
    let p = open(&app, "Missing");
    let a = app.import_media(std::slice::from_ref(&src)).unwrap().remove(0);
    insert(&app, Clip::from_media(&a, Time::ZERO));
    let status = |app: &App| app.snapshot().unwrap().media[&a.id].status;
    let away = tmp.path().join("away.mp4");
    std::fs::rename(&src, &away).unwrap();
    assert_eq!(app.check_media(true).unwrap(), 1);
    assert_eq!(status(&app), MediaStatus::Missing);
    let mut s = cl_export::ExportSettings::preset("480p-h264").unwrap();
    s.folder = tmp.path().display().to_string();
    let e = app.enqueue_export(&s).unwrap_err().to_string();
    assert!(e.contains("a.mp4"), "{e}");
    app.close_project().unwrap();
    std::fs::rename(&away, &src).unwrap();
    app.open_project(p.id).unwrap();
    assert_eq!(status(&app), MediaStatus::Ok);
    app.shutdown();
}

#[test]
fn pictures_with_numbers_become_a_video() {
    let tmp = tempfile::tempdir().unwrap();
    for (sub, alpha) in [("solid", 255), ("clear", 100)] {
        for i in 1..=10u8 {
            png(&tmp.path().join(sub).join(format!("shot_{i:03}.png")), i * 20, alpha);
        }
    }
    let (app, _) = app(tmp.path(), false);
    open(&app, "Sequence");
    let fps = FrameRate::FPS_25;
    let solid = app.import_sequence(&tmp.path().join("solid/shot_005.png"), fps).unwrap();
    assert_eq!((solid.name.as_str(), solid.info.width), ("shot (10 pictures)", 64));
    assert!((solid.info.duration.as_secs_f64() - 0.4).abs() < 0.001);
    let clear = app.import_sequence(&tmp.path().join("clear/shot_001.png"), fps).unwrap();
    assert_eq!(clear.info.video_codec.as_deref(), Some("prores"));
    assert!(app.import_sequence(&tmp.path().join("nothing.png"), fps).is_err());
    app.shutdown();
}

const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

#[test]
fn a_package_opens_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let here = tmp.path().join("here");
    let src = video(&here.join("files/Long take.mp4"), 40, "320x180");
    let same_name = video(&here.join("more/long take.mp4"), 1, "64x36");
    let cube = here.join("Look.cube");
    std::fs::write(&cube, CUBE).unwrap();
    let sticker = here.join("star.png");
    png(&sticker, 200, 255);
    let (first, _) = app(&here, false);
    let p = open(&first, "Holiday / 2026");
    let assets = first.import_media(&[src.clone(), same_name]).unwrap();
    let lut = first.import_lut(&cube).unwrap();
    let star = first.import_sticker(&[sticker]).unwrap().remove(0);
    let mut c = Clip::from_media(&assets[0], Time::ZERO);
    c.duration = Time::from_secs(2);
    if let ClipKind::Media(m) = &mut c.kind {
        m.source_in = Time::from_millis(20_400);
        m.filter = Some(cl_model::FilterInstance::new(&lut.id));
    }
    insert(&first, c);
    insert(&first, Clip::from_media(&assets[1], Time::from_secs(2)));
    let sticker = serde_json::from_value(serde_json::json!({ "type": "sticker", "stickerId": star.id })).unwrap();
    insert(&first, Clip::new("Star", Time::ZERO, Time::from_secs(1), sticker));

    for (zip, trim) in [(true, false), (false, true)] {
        let out = tmp.path().join(format!("out-{zip}"));
        let o = PackageOptions { folder: out.display().to_string(), zip, trim, unused: false };
        let r = first.package_project(&o).unwrap();
        assert!(r.missing.is_empty() && r.files >= 6, "{r:?}");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "no working files stay");

        // Another computer: other folders, and the sender's files are not there.
        let there = tmp.path().join(format!("there-{zip}"));
        let hidden = tmp.path().join("hidden");
        std::fs::rename(here.join("files"), &hidden).unwrap();
        // A LUT of the same name with other contents is there already.
        std::fs::create_dir_all(there.join("data/luts")).unwrap();
        std::fs::write(there.join("data/luts/Look.cube"), CUBE.replace("1 1 1", "0 0 0")).unwrap();
        let (second, _) = app(&there, false);
        let id = second.open_package(Path::new(&r.path)).unwrap();
        let q = second.open_project(id).unwrap();
        assert_eq!(q.name, "Holiday / 2026");
        assert_ne!(q.id, p.id);
        for a in q.media.values() {
            assert!(a.status == MediaStatus::Ok && Path::new(&a.path).starts_with(&there), "{a:?}");
        }
        let c = q.timeline.clips().find(|c| c.duration == Time::from_secs(2)).unwrap();
        let ClipKind::Media(m) = &c.kind else { panic!("media") };
        assert_eq!(m.filter.as_ref().unwrap().filter_id, "custom:Look_2");
        assert!(there.join("data/luts/Look_2.cube").exists());
        assert_eq!(second.list_custom_stickers().len(), 1);
        let long = &q.media[&m.media];
        // The same picture at the start of the clip, shortened or not.
        let shot = |path: &str, t: Time| {
            let ss = format!("{:.3}", t.as_secs_f64() - 0.01);
            let o = Proc::new("ffmpeg")
                .args(["-v", "error", "-ss", &ss, "-i", path, "-frames:v", "1", "-f", "md5", "-"])
                .output()
                .unwrap();
            assert_ne!(o.stdout, [] as [u8; 0]);
            o.stdout
        };
        if trim {
            assert!(long.info.duration < Time::from_secs(9), "{:?}", long.info.duration);
            assert!(m.source_in < Time::from_secs(4));
        } else {
            assert_eq!(m.source_in, Time::from_millis(20_400));
        }
        assert_eq!(
            shot(&long.path, m.source_in),
            shot(&hidden.join("Long take.mp4").display().to_string(), Time::from_millis(20_400))
        );
        second.shutdown();
        std::fs::rename(&hidden, here.join("files")).unwrap();
    }
    assert!(first.open_package(&src).is_err());
    first.shutdown();
}

#[test]
fn backups_templates_and_copied_media() {
    let tmp = tempfile::tempdir().unwrap();
    let src = video(&tmp.path().join("a.mp4"), 1, "64x36");
    let (app, _) = app(tmp.path(), false);
    let p = open(&app, "Mine");
    let mut settings = p.settings.clone();
    settings.copy_media = true;
    app.apply_command(&Command::SetProjectSettings { settings }).unwrap();
    let a = app.import_media(std::slice::from_ref(&src)).unwrap().remove(0);
    let dir = tmp.path().join("projects").join(p.id.to_string());
    assert!(Path::new(&a.path).starts_with(&dir), "{}", a.path);
    // Importing it again does not copy it again.
    app.import_media(&[src]).unwrap();
    assert_eq!(std::fs::read_dir(dir.join("media")).unwrap().count(), 1);
    insert(&app, Clip::from_media(&a, Time::ZERO));
    app.save_project().unwrap();
    app.close_project().unwrap();
    app.store_backup(p.id).unwrap();
    let list = app.list_backups(p.id).unwrap();
    assert_eq!((list[0].clip_count, list[0].duration), (1, Time::from_secs(1)));

    let old = app.restore_backup(p.id, list[0].at).unwrap();
    let tpl = app.save_template(p.id, "Intro").unwrap();
    // Copies keep their files when the original is gone for good.
    app.delete_project(p.id).unwrap();
    app.empty_trash(None).unwrap();
    assert_eq!(app.list_templates().unwrap()[0].name, "Intro");
    let new = app.project_from_template(tpl, "Episode 1").unwrap();
    for (id, name) in [(old, "Mine (backup)"), (new, "Episode 1")] {
        let q = app.open_project(id).unwrap();
        assert_eq!(q.name, name);
        assert!(q.media.values().all(|a| a.status == MediaStatus::Ok), "{:?}", q.media);
        assert_eq!(q.timeline.clips().count(), 1);
    }
    assert_eq!(app.list_projects().unwrap().len(), 2, "templates are not projects");
    app.delete_template(tpl).unwrap();
    assert_eq!(app.list_templates().unwrap().len(), 0);

    // A cover must be a picture.
    let (good, bad) = (tmp.path().join("cover.webp"), tmp.path().join("cover.txt"));
    image::RgbaImage::from_pixel(2000, 1000, image::Rgba([1, 2, 3, 255])).save(&good).unwrap();
    std::fs::write(&bad, "text").unwrap();
    let cover = app.set_cover(None, Some(&good)).unwrap();
    assert_eq!(image::open(&cover).unwrap().width(), 640);
    assert!(app.set_cover(None, Some(&bad)).is_err());
    assert_eq!(image::open(&cover).unwrap().width(), 640);
    app.shutdown();
}

/// The preview answers quickly while an export runs, and the export is the
/// same as one that ran alone.
#[test]
fn editing_goes_on_during_an_export() {
    let tmp = tempfile::tempdir().unwrap();
    let src = video(&tmp.path().join("a.mp4"), 12, "1280x720");
    let (app, _) = app(tmp.path(), true);
    if app.wait_engine().is_err() {
        return;
    }
    open(&app, "Both");
    let a = app.import_media(&[src]).unwrap().remove(0);
    insert(&app, Clip::from_media(&a, Time::ZERO));
    app.preview_configure(960, 540, cl_render::Quality::Full).unwrap();
    let mut s = cl_export::ExportSettings::preset("720p-h264").unwrap();
    s.folder = tmp.path().join("out").display().to_string();
    (s.hw_encode, s.audio) = (false, None);
    // x264 with a bitrate limit differs from run to run by itself.
    if let Some(v) = &mut s.video {
        v.bitrate = cl_export::Bitrate::Quality { crf: 20 };
    }
    s.name = "alone".into();
    let alone = app.wait_export(&app.enqueue_export(&s).unwrap().id).unwrap();
    assert_eq!(alone.state, ExportJobState::Done, "{:?}", alone.error);

    s.name = "beside".into();
    let job = app.enqueue_export(&s).unwrap();
    let mut waits = Vec::new();
    let mut seen = app.next_frame(0, Duration::from_secs(5)).map_or(0, |f| f.seq());
    let mut i = 0;
    while app.exporting() {
        i += 1;
        let t0 = Instant::now();
        app.seek(Time::from_frames((i * 7) % 290, FrameRate::FPS_25), true).unwrap();
        if let Some(f) = app.next_frame(seen, Duration::from_secs(2)) {
            seen = f.seq();
            waits.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let beside = app.wait_export(&job.id).unwrap();
    assert_eq!(beside.state, ExportJobState::Done, "{:?}", beside.error);
    waits.sort_by(f64::total_cmp);
    let p95 = waits[waits.len() * 95 / 100];
    println!("{} frames while exporting, p50 {:.1} ms, p95 {p95:.1} ms", waits.len(), waits[waits.len() / 2]);
    assert!(waits.len() > 20 && p95 < 150.0, "p95 {p95} ms of {}", waits.len());
    let hashes = |j: &cl_app::ExportJob| {
        let o = Proc::new("ffmpeg").args(["-v", "error", "-i", &j.path, "-f", "framemd5", "-"]).output().unwrap();
        String::from_utf8(o.stdout).unwrap()
    };
    let (x, y) = (hashes(&alone), hashes(&beside));
    let differ = x.lines().zip(y.lines()).filter(|(a, b)| a != b).count();
    assert!(x.lines().count() > 290 && differ == 0, "{differ} frames differ");

    // A still frame in another format, never over an old one.
    let o = StillOptions { format: cl_export::ImageFormat::Jpeg, width: Some(320), ..Default::default() };
    let (x, y) = (app.export_still(Time::ZERO, &o).unwrap(), app.export_still(Time::ZERO, &o).unwrap());
    assert!(x != y && image::open(&y).unwrap().width() == 320);
    // A loop range that is not longer than nothing is no loop.
    app.set_loop(Some(TimeRange { start: Time::ZERO, duration: Time::ZERO })).unwrap();
    app.shutdown();
}

#[test]
fn settings_and_text_files_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = app(dir.path(), false);
    let mut s = app.settings().unwrap();
    s.general.projects_root = Some("videos".into());
    assert!(app.set_settings(s.clone()).is_err(), "a relative folder depends on where the app was started");
    s.general.projects_root = Some("  ".into());
    app.set_settings(s).unwrap();
    assert_eq!(app.settings().unwrap().general.projects_root, None);
    let file = dir.path().join("settings.json");
    App::write_text(&file, "{}").unwrap();
    assert_eq!(App::read_text(&file).unwrap(), "{}");
    assert!(App::write_text(&dir.path().join("run.sh"), "x").is_err());
    app.shutdown();
}

#[test]
fn a_new_take_replaces_the_earlier_one() {
    let dir = tempfile::tempdir().unwrap();
    let (app, sink) = app(dir.path(), false);
    open(&app, "Voice");
    app.arm_recording().unwrap();
    assert!(wait_for(|| sink.names().contains(&"audio_meters"), 5), "level before recording");
    let take = |replace: bool| {
        app.start_recording(false).unwrap();
        assert!(app.start_recording(false).is_err(), "one take at a time");
        std::thread::sleep(Duration::from_millis(300));
        app.stop_recording(replace).unwrap().expect("a clip")
    };
    let (a, b) = (take(true), take(true));
    let p = app.snapshot().unwrap();
    let find = |id| p.timeline.clips().find(|c| c.id == id).unwrap();
    assert!(!find(a).enabled && find(b).enabled);
    assert_eq!((find(a).start, find(b).start), (Time::ZERO, Time::ZERO));
    assert_eq!(p.timeline.tracks.iter().filter(|t| !t.clips.is_empty()).count(), 2, "a lane for every take");
    // The delay of the setting is cut off the start.
    let mut s = app.settings().unwrap();
    s.audio.record_offset_ms = 100;
    app.set_settings(s).unwrap();
    let c = take(false);
    let p = app.snapshot().unwrap();
    let ClipKind::Media(m) = &p.timeline.clips().find(|x| x.id == c).unwrap().kind else { panic!("media") };
    assert_eq!(m.source_in, Time::from_millis(100));
    assert!(p.timeline.clips().find(|x| x.id == b).unwrap().enabled);
    app.disarm_recording().unwrap();
    assert!(app.stop_recording(true).unwrap().is_none());
    app.shutdown();
}

#[test]
fn slow_motion_and_drawn_ranges_are_computed_in_the_background() {
    let tmp = tempfile::tempdir().unwrap();
    let file = video(&tmp.path().join("v.mp4"), 3, "320x180");
    let (app, sink) = app(tmp.path(), true);
    let id = open(&app, "Slow").id;
    app.wait_engine().unwrap();
    let a = app.import_media(&[file]).unwrap().remove(0);
    let mut clip = Clip::from_media(&a, Time::from_secs(4));
    clip.duration = Time::from_secs(4);
    let clip_id = clip.id;
    if let ClipKind::Media(m) = &mut clip.kind {
        m.source_in = Time::from_secs(1);
        m.speed = cl_model::Speed::constant(0.25);
        m.smooth = true;
    }
    insert(&app, clip);

    // One second of 25 fps at a quarter of the speed, shown at 30 fps: 5 pictures for each frame.
    assert!(app.make_smooth(clip_id).unwrap());
    assert!(wait_for(|| !app.snapshot().unwrap().media[&a.id].proxy.smooth.is_empty(), 60));
    let part = app.snapshot().unwrap().media[&a.id].proxy.smooth[0].clone();
    assert_eq!(part.fps, cl_core::Rational::new(125, 1).unwrap());
    assert_eq!(part.start, Time::from_millis(800));
    assert_eq!(part.duration, Time::from_millis(1400));
    assert!(wait_for(|| !app.make_smooth(clip_id).unwrap(), 10), "it is there already");

    // Drawing a range.
    let range = TimeRange::new(Time::from_secs(1), Time::from_secs(1));
    app.render_range(range).unwrap();
    assert!(wait_for(|| !app.rendered_ranges().unwrap().is_empty(), 60));
    let fresh = |app: &App| app.rendered_ranges().unwrap().iter().map(|r| r.fresh).collect::<Vec<_>>();
    assert_eq!(fresh(&app), [true]);
    let set = |app: &App, patch: serde_json::Value| {
        app.apply_command(&Command::SetClipProps { id: clip_id, patch }).unwrap();
    };
    // A label or the loudness does not show; opacity does, until it is undone.
    set(&app, serde_json::json!({ "label": "red", "kind": { "audio": { "muted": true } } }));
    assert_eq!(fresh(&app), [true]);
    sink.take();
    set(&app, serde_json::json!({ "kind": { "visual": { "opacity": { "base": 0.5 } } } }));
    assert_eq!(fresh(&app), [false]);
    assert!(sink.take().iter().any(|e| matches!(e, AppEvent::RenderedRanges(r) if !r[0].fresh)));
    app.undo().unwrap();
    assert_eq!(fresh(&app), [true]);
    // They survive a restart of the project, and can be thrown away.
    app.close_project().unwrap();
    app.open_project(id).unwrap();
    assert_eq!(fresh(&app), [true]);
    app.clear_rendered().unwrap();
    assert_eq!(fresh(&app), [] as [bool; 0]);
    assert!(app.render_range(TimeRange::new(Time::from_secs(9), Time::from_secs(1))).is_err());
    app.shutdown();
}

#[test]
fn colours_can_be_matched_and_neutralised() {
    let tmp = tempfile::tempdir().unwrap();
    let picture = |name: &str, f: fn(f32) -> [f32; 3]| {
        let path = tmp.path().join(name);
        let img = image::RgbImage::from_fn(192, 108, |x, y| {
            let v = 0.15 + 0.6 * (x as f32 / 191.0) + 0.1 * (y as f32 / 107.0);
            image::Rgb(f(v).map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8))
        });
        img.save(&path).unwrap();
        path
    };
    // A good picture, and one that is dark and orange.
    let good = picture("good.png", |v| [v, v, v]);
    let bad = picture("bad.png", |v| [v * 0.72, v * 0.64, v * 0.52]);
    let (app, _) = app(tmp.path(), true);
    open(&app, "Match");
    app.wait_engine().unwrap();
    let list = app.import_media(&[good, bad]).unwrap();
    let mut ids = Vec::new();
    for (i, a) in list.iter().enumerate() {
        let mut c = Clip::from_media(a, Time::from_secs(2));
        c.start = Time::from_secs(2 * i as i64);
        c.duration = Time::from_secs(2);
        ids.push(c.id);
        insert(&app, c);
    }
    let t = Time::from_secs(3);
    let mean = |t: Time| {
        let img = image::load_from_memory(&app.preview_frame(t, 192).unwrap()).unwrap().to_rgb8();
        let n = img.pixels().len() as f32;
        img.pixels().fold([0.0f32; 3], |s, p| std::array::from_fn(|i| s[i] + f32::from(p.0[i]) / n))
    };
    let apply = |g: &cl_app::FittedGrade| {
        let mut a = serde_json::Map::new();
        for (k, v) in [
            ("temperature", Some(g.temperature)),
            ("tint", Some(g.tint)),
            ("exposure", g.exposure),
            ("contrast", g.contrast),
            ("saturation", g.saturation),
        ] {
            if let Some(v) = v {
                a.insert(k.into(), serde_json::json!({ "base": v }));
            }
        }
        let patch = serde_json::json!({ "kind": { "adjustment": a } });
        app.apply_command(&Command::SetClipProps { id: ids[1], patch }).unwrap();
    };
    let before = mean(t);
    assert!(before[0] - before[2] > 22.0, "{before:?}");

    let g = app.fit_grade(ids[1], t, cl_app::GradeGoal::Neutral { x: 0.5, y: 0.5 }).unwrap();
    assert!(g.exposure.is_none());
    apply(&g);
    let m = mean(t);
    assert!((m[0] - m[2]).abs() < 12.0 && (m[0] - m[1]).abs() < 12.0, "{g:?} {m:?}");

    let g = app.fit_grade(ids[1], t, cl_app::GradeGoal::Frame { time: Time::from_secs(1) }).unwrap();
    apply(&g);
    let (m, want) = (mean(t), mean(Time::from_secs(1)));
    for i in 0..3 {
        assert!((m[i] - want[i]).abs() < 8.0, "{g:?}: {m:?} is not {want:?}");
    }
    // Away from the clip there is nothing to measure.
    assert!(app.fit_grade(ids[1], Time::from_secs(1), cl_app::GradeGoal::Neutral { x: 0.5, y: 0.5 }).is_err());
    app.shutdown();
}
