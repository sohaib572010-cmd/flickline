//! Headless playback tests against a fake clock (§21.3).
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::Time;
use cl_engine::clock::{Clock, FakeClock};
use cl_engine::{Playback, Services};
use cl_model::*;
use cl_render::{AdapterPref, Quality};
use std::sync::Arc;
use std::time::Duration;

struct Shared(Arc<FakeClock>);
impl Clock for Shared {
    fn now_us(&self) -> i64 {
        self.0.now_us()
    }
}

fn project() -> Arc<Project> {
    let mut p = new_project("pb");
    let mut t = TextClip::new("Playback");
    t.style.stroke.enabled = true;
    let c = Clip::new("t", Time::ZERO, Time::from_secs(3), ClipKind::Text(t));
    apply(
        &mut p,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c], mode: Default::default() },
    )
    .expect("insert");
    Arc::new(p)
}

fn services() -> Option<Arc<Services>> {
    Services::new(&AdapterPref::Auto, 256 << 20, 256 << 20).ok().map(Arc::new)
}

#[test]
fn paused_seek_renders_exact_frame_and_coalesces() {
    let Some(svc) = services() else { return };
    let pb = Playback::start(svc, project(), None);
    pb.configure(320, 180, Quality::Full);
    for i in 0..30 {
        pb.seek(Time::from_millis(i * 10), true);
    }
    pb.seek(Time::from_millis(1500), false);
    let pkt = pb.slot.next_after(0, Duration::from_secs(5)).expect("frame");
    assert_eq!(pkt.size(), (320, 180));
    std::thread::sleep(Duration::from_millis(300));
    let last = pb.slot.latest().expect("latest");
    assert_eq!(last.pts(), Time::from_millis(1500).floor_to_frame(cl_core::FrameRate::FPS_30).0);
    let st = pb.stats();
    assert!(st.coalesced_seeks > 0, "{st:?}");
    assert!(st.rendered < 31, "seeks were coalesced: {st:?}");
}

#[test]
fn realtime_playback_no_drops_and_late_frames_dropped() {
    let Some(svc) = services() else { return };
    let fake = Arc::new(FakeClock::default());
    let f2 = fake.clone();
    let pb = Playback::start(svc, project(), Some(Box::new(move || Box::new(Shared(f2.clone())))));
    pb.configure(320, 180, Quality::Full);
    pb.seek(Time::ZERO, false);
    let _ = pb.slot.next_after(0, Duration::from_secs(5));
    pb.play(1.0);
    // Advance the clock in 1 ms steps at ~real pace for 1 s of media.
    for _ in 0..1000 {
        fake.advance_us(1000);
        std::thread::sleep(Duration::from_micros(1000));
    }
    let st = pb.stats();
    assert_eq!(st.dropped, 0, "{st:?}");
    assert!(st.rendered >= 28, "{st:?}");
    // Producer stays ahead of the clock within the read-ahead window.
    assert!(st.min_lead_us > -34_000, "{st:?}");
    // Jump the clock forward 1 s: the frames in between are dropped, not stalled.
    fake.advance_us(1_000_000);
    std::thread::sleep(Duration::from_millis(200));
    let st2 = pb.stats();
    // 30 frames span the jump; up to 10 (the read-ahead window) were already rendered ahead.
    assert!(st2.dropped >= 15, "{st2:?}");
    pb.pause();
}

#[test]
fn loop_range_wraps_and_keeps_playing() {
    let Some(svc) = services() else { return };
    let pb = Playback::start(svc, project(), None);
    pb.configure(160, 90, Quality::Quarter);
    let range = cl_core::TimeRange::new(Time::from_millis(500), Time::from_millis(300));
    pb.set_loop(Some(range));
    pb.seek(range.start, false);
    let _ = pb.slot.next_after(0, Duration::from_secs(5));
    pb.play(1.0);
    std::thread::sleep(Duration::from_millis(1100));
    let st = pb.stats();
    pb.pause();
    // Over ~3.5 passes of a 0.3 s range at 30 fps, frames keep coming and the
    // playhead stays inside the range (previously the worker spun at the end).
    assert!(st.rendered >= 20, "{st:?}");
    let pos = Time(st.position);
    assert!(pos >= range.start && pos < range.end(), "{st:?}");
}

#[test]
fn scrubbing_settles_back_to_full_quality() {
    use cl_engine::packet::{FLAG_PAUSED, FLAG_SCRUB};
    let Some(svc) = services() else { return };
    let pb = Playback::start(svc, project(), None);
    pb.configure(320, 180, Quality::Full);
    let first = pb.slot.next_after(0, Duration::from_secs(5)).expect("initial frame");
    // Scrub, then stop moving without a final non-scrub seek (e.g. the pointer
    // is held still): the frame must be re-rendered at full quality.
    pb.seek(Time::from_millis(700), true);
    let scrub = pb.slot.next_after(first.seq(), Duration::from_secs(5)).expect("scrub frame");
    assert_ne!(scrub.flags() & FLAG_SCRUB, 0);
    let settled = pb.slot.next_after(scrub.seq(), Duration::from_secs(5)).expect("settled frame");
    assert_ne!(settled.flags() & FLAG_PAUSED, 0, "re-rendered at full quality after scrubbing stops");
    assert_eq!(settled.pts(), scrub.pts());
    // A plain seek after scrubbing renders at full quality right away
    // (previously the worker stayed in the scrubbing state forever).
    pb.seek(Time::from_millis(900), true);
    pb.seek(Time::from_millis(1200), false);
    std::thread::sleep(Duration::from_millis(300));
    let last = pb.slot.latest().expect("latest");
    assert_ne!(last.flags() & FLAG_PAUSED, 0);
    assert_eq!(last.pts(), Time::from_millis(1200).floor_to_frame(cl_core::FrameRate::FPS_30).0);
}

/// A preview resize (or project edit) during playback must not restart the
/// frame schedule: the clock keeps running from the start of the audio epoch,
/// so restarting the frame index at 0 made the video skip ahead by the time
/// already played and stay ahead of the audio.
#[test]
fn resize_during_playback_keeps_video_on_the_clock() {
    let Some(svc) = services() else { return };
    let fake = Arc::new(FakeClock::default());
    let f2 = fake.clone();
    let pb = Playback::start(svc, project(), Some(Box::new(move || Box::new(Shared(f2.clone())))));
    pb.configure(320, 180, Quality::Full);
    pb.seek(Time::ZERO, false);
    let _ = pb.slot.next_after(0, Duration::from_secs(5));
    pb.play(1.0);
    for _ in 0..1000 {
        fake.advance_us(1000);
        std::thread::sleep(Duration::from_micros(1000));
    }
    pb.configure(256, 144, Quality::Full);
    pb.set_project(project(), 0);
    for _ in 0..200 {
        fake.advance_us(1000);
        std::thread::sleep(Duration::from_micros(1000));
    }
    let pos = Time(pb.stats().position);
    // Clock is at 1.2 s; the producer may be up to the read-ahead window ahead.
    assert!(pos >= Time::from_millis(1100) && pos <= Time::from_millis(1400), "{pos:?}");
    let last = pb.slot.latest().expect("frame");
    assert_eq!(last.size(), (256, 144), "frames after the resize use the new size");
    pb.pause();
}

#[test]
fn slow_gesture_steps_are_half_size_and_settle_sharp() {
    let Some(svc) = services() else { return };
    let base = project();
    let pb = Playback::start(svc, base.clone(), None);
    pb.set_step_budget_ms(0.01); // every step counts as slow
    pb.configure(1600, 900, Quality::Full);
    let mut after = pb.slot.next_after(0, Duration::from_secs(5)).expect("frame").seq();
    let mut sizes = Vec::new();
    for step in 1..=6 {
        pb.set_project(Arc::new(Project::clone(&base)), step);
        let f = pb.slot.next_after(after, Duration::from_secs(5)).expect("step");
        after = f.seq();
        sizes.push(f.size());
    }
    assert_eq!(sizes.last(), Some(&(800, 450)), "{sizes:?}");
    // The hand rests: a sharp picture of the same step.
    let f = pb.slot.next_after(after, Duration::from_secs(5)).expect("sharp");
    assert_eq!((f.size(), f.live_seq()), ((1600, 900), 6));
    // The next step is small again, the committed state is sharp at once.
    pb.set_project(Arc::new(Project::clone(&base)), 7);
    let f = pb.slot.next_after(f.seq(), Duration::from_secs(5)).expect("step");
    assert_eq!(f.size(), (800, 450));
    pb.set_project(base, 0);
    let f = pb.slot.next_after(f.seq(), Duration::from_secs(5)).expect("committed");
    assert_eq!((f.size(), f.live_seq()), ((1600, 900), 0));
}

#[test]
fn a_drawn_part_plays_like_the_timeline_until_it_changes() {
    let Some(services) = services() else { return };
    let p = project();
    let fps = p.settings.fps;
    let range = cl_core::TimeRange::new(Time::from_frames(10, fps), Time::from_frames(20, fps));
    let (w, h) = (640, 360);
    let real = |p: &Project, n: i64, split| {
        services.render_packet(p, Time::from_frames(n, fps), w, h, Quality::Full, 1, 0, 0, split).expect("packet")
    };
    let dir = std::env::temp_dir().join(format!("flickline-part-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("a.cljpg");
    let mut n = 10;
    let next = || {
        n += 1;
        (n <= 30).then(|| real(&p, n - 1, None).bytes[cl_engine::packet::HEADER..].to_vec())
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    cl_media::proxy::store(next, (w, h), &path, fps, 20, &cancel, &mut |_| {}).expect("store");
    let part = cl_engine::RenderedPart {
        range,
        signature: cl_engine::rendered::signature(&p, range),
        frames: Arc::new(cl_media::proxy::ProxyReader::open(&path).expect("open")),
    };
    assert_eq!(part.frames.meta.count, 20);
    services.rendered.set(vec![part], &p);
    // Within one step of the picture it replaces, on average.
    for n in [10, 17, 29] {
        let (a, b) = (services.rendered.packet(Time::from_frames(n, fps), 1, 0).expect("stored"), real(&p, n, None));
        assert_eq!((a.size(), a.strides(), a.bytes.len()), (b.size(), b.strides(), b.bytes.len()));
        let head = cl_engine::packet::HEADER;
        let diff: u64 = a.bytes[head..].iter().zip(&b.bytes[head..]).map(|(x, y)| u64::from(x.abs_diff(*y))).sum();
        let mean = diff as f64 / (a.bytes.len() - head) as f64;
        assert!(mean < 1.0, "frame {n}: {mean}");
    }
    assert!(services.rendered.packet(Time::from_frames(30, fps), 1, 0).is_none());
    let mut other = Project::clone(&p);
    other.settings.background = CanvasFill::Color { color: cl_core::Color::WHITE };
    services.rendered.check(&other);
    assert!(services.rendered.packet(Time::from_frames(17, fps), 1, 0).is_none());
    services.rendered.check(&p);
    assert!(services.rendered.packet(Time::from_frames(17, fps), 1, 0).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_split_view_shows_the_picture_without_its_colour() {
    let Some(services) = services() else { return };
    let mut p = new_project("split");
    let mut s = ShapeClip::new(ShapeKind::Rectangle);
    s.fill = Some(Fill::Solid { color: cl_core::Color::from_hex("#ff0000").expect("colour") });
    s.size = cl_core::Vec2::splat(4000.0);
    p.timeline.tracks.insert(0, Track::new(TrackKind::Video));
    p.timeline.tracks[0].clips.push(Clip::new("s", Time::ZERO, Time::from_secs(2), ClipKind::Shape(s)));
    let mut a = AdjustmentClip::default();
    a.adjustment.saturation = Animatable::constant(-100.0);
    p.timeline.tracks.insert(0, Track::new(TrackKind::Adjustment));
    p.timeline.tracks[0].clips.push(Clip::new("a", Time::ZERO, Time::from_secs(2), ClipKind::Adjustment(a)));
    let packet =
        services.render_packet(&p, Time::ZERO, 64, 32, Quality::Full, 1, 0, 0, Some(0.5)).expect("packet").bytes;
    let v = |x: usize| {
        let (_, c_stride, y, c, _) = cl_render::I420Frame::layout(64, 32);
        packet[cl_engine::packet::HEADER + y + c + 8 * c_stride as usize + x]
    };
    // Red on the left, grey on the right.
    assert!(v(4) > 200 && v(12) > 200, "{} {}", v(4), v(12));
    assert!((120..=136).contains(&v(20)), "{}", v(20));
}
