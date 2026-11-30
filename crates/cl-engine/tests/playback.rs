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
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![c] }).expect("insert");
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
    pb.set_project(project());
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
