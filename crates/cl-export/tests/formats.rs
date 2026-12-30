//! Every combination of container, codec and sound the dialog offers, checked
//! with ffprobe, and the extras: transparency, 10 bit, subtitles, chapters,
//! animations and image sequences.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use cl_core::{FrameRate, MarkerId, MediaId, Time};
use cl_export::compat::{CONTAINERS, export_caps};
use cl_export::*;
use cl_media::{MediaPool, PcmPool, probe};
use cl_model::*;
use cl_render::{AdapterPref, GpuContext, Renderer};
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Lab {
    dir: tempfile::TempDir,
    p: Project,
    media: MediaPool,
    pcm: PcmPool,
    renderer: Renderer,
}

/// One second: moving picture with sound in the left half, two captions and two markers.
fn lab() -> Option<Lab> {
    Proc::new("ffmpeg").arg("-version").output().ok()?;
    let ctx = GpuContext::new(&AdapterPref::Auto).ok()?;
    let dir = tempfile::tempdir().expect("tmp");
    let src = dir.path().join("src.mp4");
    let ok = Proc::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=1"])
        .args(["-f", "lavfi", "-i", "sine=frequency=330:duration=1", "-pix_fmt", "yuv420p"])
        .arg(&src)
        .status()
        .expect("ffmpeg");
    assert!(ok.success());
    let (kind, info) = probe(&src).expect("probe");
    let asset = MediaAsset {
        id: MediaId::new(),
        name: "src".into(),
        path: src.display().to_string(),
        rel_path: None,
        kind,
        info,
        content_hash: "h".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    };
    let mut p = new_project("formats");
    p.settings.canvas = Canvas { width: 640, height: 360, preset: AspectPreset::R16x9 };
    apply(&mut p, &Command::ImportMedia { assets: vec![asset.clone()] }).expect("import");
    let mut clip = Clip::from_media(&asset, Time::ZERO);
    clip.duration = Time::from_secs(1);
    let v = clip.visual_mut().expect("visual");
    v.scale = Animatable::constant(cl_core::Vec2::new(0.5, 0.5));
    v.position = Animatable::constant(cl_core::Vec2::new(-0.5, 0.0));
    let cue = |text: &str, ms: i64| {
        let mut c = Clip::from_media(&asset, Time::from_millis(ms));
        c.duration = Time::from_millis(400);
        c.kind = ClipKind::Caption(serde_json::from_value(serde_json::json!({ "text": text })).expect("caption"));
        c
    };
    let insert = |track, clips| Command::InsertClips { at: Time::ZERO, track, clips, mode: Default::default() };
    apply(&mut p, &insert(TrackTarget::Main, vec![clip])).expect("insert");
    apply(&mut p, &insert(TrackTarget::Auto, vec![cue("first", 0), cue("second", 500)])).expect("captions");
    for (ms, label) in [(0, "Intro; one"), (500, "")] {
        p.timeline.markers.push(Marker {
            id: MarkerId::new(),
            time: Time::from_millis(ms),
            color: "#f00".into(),
            label: label.into(),
            duration: Time::ZERO,
            note: String::new(),
        });
    }
    let (media, pcm) = (MediaPool::default(), PcmPool::default());
    media.sync_assets(p.media.values());
    pcm.sync_assets(p.media.values());
    let renderer = Renderer::new(ctx, cl_render::effects::ShaderLibrary::default()).expect("renderer");
    Some(Lab { dir, p, media, pcm, renderer })
}

impl Lab {
    fn settings(&self, name: &str) -> ExportSettings {
        let mut s = ExportSettings::preset("480p-h264").expect("preset");
        s.name = name.into();
        s.folder = self.dir.path().display().to_string();
        s.hw_encode = false;
        let v = s.video.as_mut().expect("video");
        v.size = Some([320, 180]);
        v.speed = EncodeSpeed::Fast;
        s
    }

    fn run(&mut self, s: &ExportSettings) -> Result<ExportResult, ExportError> {
        let mut ctx = ExportContext { renderer: &mut self.renderer, frames: &self.media, pcm: &self.pcm, pause: None };
        export(&self.p, s, &mut ctx, &mut |_| {}, &AtomicBool::new(false))
    }

    /// Nothing but finished files.
    fn assert_clean(&self) {
        let left: Vec<_> = std::fs::read_dir(self.dir.path())
            .expect("dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(left.is_empty(), "left over: {left:?}");
    }
}

fn ffprobe(path: &Path) -> serde_json::Value {
    let out = Proc::new("ffprobe")
        .args(["-v", "error", "-of", "json", "-show_format", "-show_streams", "-show_chapters", "-count_frames"])
        .arg(path)
        .output()
        .expect("ffprobe");
    assert!(out.stderr.is_empty(), "{}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).expect("json")
}

fn stream<'a>(v: &'a serde_json::Value, kind: &str) -> Option<&'a serde_json::Value> {
    v["streams"].as_array()?.iter().find(|s| s["codec_type"] == kind)
}

fn duration(v: &serde_json::Value) -> f64 {
    v["format"]["duration"].as_str().and_then(|d| d.parse().ok()).expect("duration")
}

/// One pixel (RGBA) of a frame of the file, as ffmpeg decodes it.
fn pixel(path: &Path, decoder: &[&str], x: u32, y: u32) -> [u8; 4] {
    let out = Proc::new("ffmpeg")
        .args(["-v", "error"])
        .args(decoder)
        .arg("-i")
        .arg(path)
        .args(["-vf", &format!("crop=1:1:{x}:{y}:exact=1,format=rgba"), "-frames:v", "1", "-f", "rawvideo", "-"])
        .output()
        .expect("ffmpeg");
    out.stdout.get(..4).and_then(|b| b.try_into().ok()).unwrap_or_else(|| {
        panic!("no pixel of {}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
    })
}

fn video_name(c: VideoCodec) -> &'static str {
    match c {
        VideoCodec::H264 => "h264",
        VideoCodec::Hevc => "hevc",
        VideoCodec::Av1 => "av1",
        VideoCodec::Prores => "prores",
        VideoCodec::Vp9 => "vp9",
    }
}

fn sound_name(f: AudioFormat) -> &'static str {
    match f {
        AudioFormat::Aac => "aac",
        AudioFormat::Mp3 => "mp3",
        AudioFormat::Wav => "pcm_s16le",
        AudioFormat::Wav24 => "pcm_s24le",
        AudioFormat::Flac => "flac",
        AudioFormat::Opus => "opus",
    }
}

fn table(container: Container) {
    let Some(mut lab) = lab() else { return };
    let caps = export_caps(encoder::probe());
    let Some(cc) = caps.containers.iter().find(|c| c.container == container) else { return };
    let mut n = 0;
    // Every codec once with every sound format at least once.
    for i in 0..cc.codecs.len().max(cc.audio.len()) {
        let codec = cc.codecs[i % cc.codecs.len()];
        let sound = cc.audio[i % cc.audio.len()];
        let mut s = lab.settings(&format!("f{i}"));
        let v = s.video.as_mut().expect("video");
        (v.container, v.codec, v.fps) = (container, codec, FrameRate::FPS_25);
        s.audio.as_mut().expect("audio").format = sound;
        let r = lab.run(&s).unwrap_or_else(|e| panic!("{container:?} {codec:?} {sound:?}: {e}"));
        let what = format!("{container:?} {codec:?} {sound:?} by {}", r.encoder);
        let j = ffprobe(Path::new(&r.path));
        let vs = stream(&j, "video").expect("video");
        assert_eq!(vs["codec_name"], video_name(codec), "{what}");
        assert_eq!((vs["width"].as_u64(), vs["height"].as_u64()), (Some(320), Some(180)), "{what}");
        assert_eq!(vs["nb_read_frames"], "25", "{what}");
        for tag in ["color_space", "color_transfer", "color_primaries"] {
            assert_eq!(vs[tag], "bt709", "{what}: {tag}");
        }
        let a = stream(&j, "audio").expect("audio");
        assert_eq!(a["codec_name"], sound_name(sound), "{what}");
        assert_eq!(a["channels"], 2, "{what}");
        assert!((duration(&j) - 1.0).abs() < 0.09, "{what}: {} s", duration(&j));
        assert!(r.size > 1000 && r.summary.contains("320×180") && r.notice.is_none(), "{what}: {r:?}");
        n += 1;
    }
    assert!(n > 0);
    lab.assert_clean();
}

#[test]
fn every_mp4() {
    table(Container::Mp4);
}

#[test]
fn every_mov() {
    table(Container::Mov);
}

#[test]
fn every_webm() {
    table(Container::Webm);
}

#[test]
fn every_mkv() {
    table(Container::Mkv);
}

#[test]
fn every_sound_file() {
    let Some(mut lab) = lab() else { return };
    for f in export_caps(encoder::probe()).audio {
        let mut s = lab.settings(sound_name(f));
        s.video = None;
        s.tags.title = "My sound".into();
        s.audio = Some(AudioSettings { format: f, sample_rate: 48_000, bitrate_kbps: 128, mono: true });
        let r = lab.run(&s).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        let j = ffprobe(Path::new(&r.path));
        let a = stream(&j, "audio").expect("audio");
        assert_eq!((a["codec_name"].as_str(), a["channels"].as_u64()), (Some(sound_name(f)), Some(1)), "{f:?}");
        assert!((duration(&j) - 1.0).abs() < 0.09, "{f:?}: {}", duration(&j));
    }
    lab.assert_clean();
}

#[test]
fn impossible_combinations_are_refused() {
    let Some(mut lab) = lab() else { return };
    let mut refused = 0;
    for container in CONTAINERS {
        for codec in compat::CODECS {
            let mut s = lab.settings("no");
            let v = s.video.as_mut().expect("video");
            (v.container, v.codec) = (container, codec);
            s.audio = None;
            if !compat::video_codecs(container).contains(&codec) {
                assert!(matches!(lab.run(&s), Err(ExportError::Unsupported(_))), "{container:?} {codec:?}");
                refused += 1;
            }
        }
    }
    assert_eq!(refused, 6);
}

#[test]
fn deep_colour_transparency_and_other_shapes() {
    let Some(mut lab) = lab() else { return };
    let caps = export_caps(encoder::probe());
    for c in &caps.codecs {
        if c.ten_bit && c.codec != VideoCodec::Prores {
            let mut s = lab.settings(&format!("deep-{}", video_name(c.codec)));
            let v = s.video.as_mut().expect("video");
            (v.container, v.codec, v.ten_bit) = (Container::Mkv, c.codec, true);
            let r = lab.run(&s).unwrap_or_else(|e| panic!("{:?}: {e}", c.codec));
            let j = ffprobe(Path::new(&r.path));
            assert_eq!(stream(&j, "video").expect("video")["pix_fmt"], "yuv420p10le", "{:?}", c.codec);
        }
        for container in &c.alpha {
            let mut s = lab.settings(&format!("alpha-{}-{}", video_name(c.codec), container.ext()));
            let v = s.video.as_mut().expect("video");
            (v.container, v.codec, v.alpha) = (*container, c.codec, true);
            s.audio = None;
            s.no_burned_captions = true;
            let r = lab.run(&s).unwrap_or_else(|e| panic!("{:?} {container:?}: {e}", c.codec));
            let decoder: &[&str] = if c.codec == VideoCodec::Vp9 { &["-c:v", "libvpx-vp9"] } else { &[] };
            let path = Path::new(&r.path);
            assert!(pixel(path, decoder, 80, 90)[3] > 250, "{:?} {container:?}: the picture is solid", c.codec);
            assert!(pixel(path, decoder, 300, 90)[3] < 5, "{:?} {container:?}: beside it nothing", c.codec);
        }
    }
    // A square file from a wide canvas: bars, or cut off.
    for (fit, top) in [(FrameFit::Contain, 0), (FrameFit::Cover, 255)] {
        lab.p.settings.background = CanvasFill::Color { color: cl_core::Color::WHITE };
        let mut s = lab.settings(&format!("{fit:?}"));
        let v = s.video.as_mut().expect("video");
        (v.size, v.fit) = (Some([240, 240]), fit);
        s.no_burned_captions = true;
        let r = lab.run(&s).expect("square");
        let j = ffprobe(Path::new(&r.path));
        assert_eq!(stream(&j, "video").expect("video")["width"], 240);
        let px = pixel(Path::new(&r.path), &[], 200, 8);
        assert!(px[0].abs_diff(top) < 6, "{fit:?}: {px:?}");
    }
}

#[test]
fn subtitles_chapters_tags_and_size() {
    let Some(mut lab) = lab() else { return };
    for container in CONTAINERS {
        let mut s = lab.settings(&format!("extras-{}", container.ext()));
        let v = s.video.as_mut().expect("video");
        v.container = container;
        if container == Container::Webm {
            v.codec = VideoCodec::Vp9;
            s.audio.as_mut().expect("audio").format = AudioFormat::Opus;
        }
        s.subtitles = SubtitleMode::Track;
        s.chapters = true;
        s.tags = ExportTags { title: "A = B".into(), author: "Someone".into(), comment: String::new() };
        let r = lab.run(&s).unwrap_or_else(|e| panic!("{container:?}: {e}"));
        let j = ffprobe(Path::new(&r.path));
        assert!(stream(&j, "subtitle").is_some(), "{container:?}: no subtitles");
        let names: Vec<_> =
            j["chapters"].as_array().expect("chapters").iter().map(|c| c["tags"]["title"].clone()).collect();
        assert_eq!(names, ["Intro; one", "Chapter 2"], "{container:?}");
        let tags = &j["format"]["tags"];
        assert_eq!(tags.get("title").or_else(|| tags.get("TITLE")).expect("title"), "A = B", "{container:?}");
    }
    // Beside the file; a range starts the captions at its own zero.
    let mut s = lab.settings("beside");
    s.subtitles = SubtitleMode::File;
    s.range = Some(cl_core::TimeRange { start: Time::from_millis(300), duration: Time::from_millis(500) });
    lab.run(&s).expect("beside");
    let srt = std::fs::read_to_string(lab.dir.path().join("beside.srt")).expect("srt");
    assert!(srt.contains("00:00:00,000 --> 00:00:00,100"), "{srt}");
    assert!(srt.contains("00:00:00,100 --> 00:00:00,500"), "{srt}");

    let mut s = lab.settings("small");
    s.video.as_mut().expect("video").bitrate = Bitrate::TargetSize { mb: 0.1 };
    let r = lab.run(&s).expect("target size");
    assert!((60_000..115_000).contains(&r.size), "{} bytes for a target of 100 kB", r.size);
    lab.assert_clean();
}

#[test]
fn animations_and_image_sequences() {
    let Some(mut lab) = lab() else { return };
    for format in export_caps(encoder::probe()).animations {
        for alpha in [false, true] {
            let mut s = lab.settings(&format!("{}-{alpha}", format.ext()));
            if format == AnimationFormat::Apng {
                s.name.push_str("-a");
            }
            (s.video, s.audio) = (None, None);
            s.gif = Some(GifSettings { width: 160, fps: 10, format, once: false, no_dither: false, alpha });
            s.no_burned_captions = true;
            let r = lab.run(&s).unwrap_or_else(|e| panic!("{format:?}: {e}"));
            assert_eq!(r.frames, 10);
            // ffmpeg cannot read animated WebP; its first bytes must do there.
            if format == AnimationFormat::Webp {
                let b = std::fs::read(&r.path).expect("webp");
                assert!(b.starts_with(b"RIFF") && b.windows(4).any(|w| w == b"ANIM"));
                continue;
            }
            let j = ffprobe(Path::new(&r.path));
            assert_eq!(stream(&j, "video").expect("video")["nb_read_frames"], "10", "{format:?}");
            let side = pixel(Path::new(&r.path), &[], 150, 45);
            assert_eq!(side[3] < 5, alpha, "{format:?} alpha {alpha}: {side:?}");
        }
    }
    for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp] {
        let mut s = lab.settings(&format!("50% {}", format.ext()));
        (s.video, s.audio) = (None, None);
        s.images = Some(ImageSettings { format, resolution: Resolution::P480, fps: FrameRate::FPS_25, alpha: true });
        s.range = Some(cl_core::TimeRange { start: Time::ZERO, duration: Time::from_millis(200) });
        let r = lab.run(&s).unwrap_or_else(|e| panic!("{format:?}: {e}"));
        let name = |i: u32| Path::new(&r.path).join(format!("50% {0}_{i:05}.{0}", format.ext()));
        assert!(name(1).exists() && name(5).exists() && !name(6).exists(), "{format:?}");
        assert_eq!(ffprobe(&name(3))["streams"][0]["width"], 854);
        // Again: refused, then replaced; a stranger's file stops that.
        assert!(matches!(lab.run(&s), Err(ExportError::Exists(_))));
        s.overwrite = true;
        lab.run(&s).expect("replaced");
        std::fs::write(Path::new(&r.path).join("notes.txt"), "mine").expect("write");
        assert!(lab.run(&s).is_err());
        assert!(name(1).exists() && Path::new(&r.path).join("notes.txt").exists());
    }
    lab.assert_clean();
}

#[test]
fn a_paused_export_rests_and_goes_on() {
    let Some(mut lab) = lab() else { return };
    let s = lab.settings("paused");
    let path: PathBuf = lab.dir.path().join("paused.mp4");
    let pause = std::sync::Arc::new(AtomicBool::new(true));
    let other = pause.clone();
    let t0 = Instant::now();
    let waker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!path.exists(), "nothing is finished while paused");
        other.store(false, Ordering::Release);
    });
    let mut ctx = ExportContext { renderer: &mut lab.renderer, frames: &lab.media, pcm: &lab.pcm, pause: Some(&pause) };
    export(&lab.p, &s, &mut ctx, &mut |_| {}, &AtomicBool::new(false)).expect("export");
    waker.join().expect("paused");
    assert!(t0.elapsed() >= Duration::from_millis(1500));
    lab.assert_clean();
}
