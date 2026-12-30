//! Exchange of timelines with other programs: `OpenTimelineIO` JSON (both
//! ways), FCPXML 1.10 and CMX3600 EDL (export). What a format cannot hold is
//! listed in a report instead of being dropped silently.

mod edl;
mod fcpxml;
mod otio;

pub use edl::edl;
pub use fcpxml::fcpxml;
pub use otio::{Imported, from_otio, to_otio};

use cl_core::{Rational, Time};
use cl_model::{Clip, ClipKind, MediaClip, Project, Speed, Track};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// A written timeline and what it leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub text: String,
    pub notes: Vec<String>,
}

type Notes = BTreeSet<String>;

fn note(notes: &mut Notes, text: &str) {
    if !notes.contains(text) {
        notes.insert(text.to_owned());
    }
}

/// Path → `file://` URL.
fn file_url(path: &str) -> String {
    let p = cl_core::plain_path(path).replace('\\', "/");
    // `//server/share` already carries its host, `/home` has none, `C:/` lacks the slash.
    let mut out = String::from(if p.starts_with("//") {
        "file:"
    } else if p.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `file://` URL or plain path → path.
fn path_of(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else { return url.to_owned() };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let share = !rest.starts_with('/');
    let raw = rest.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex =
            (raw[i] == b'%').then(|| rest.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(b) = hex {
            out.push(b);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    let p = String::from_utf8_lossy(&out).into_owned();
    // `/C:/Videos` is a Windows path.
    match p.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => p[1..].to_owned(),
        // `file://server/share/a.mp4`
        _ if share => format!("//{p}"),
        _ => p,
    }
}

/// Nominal timecode `HH:MM:SS:FF`, without drop frames.
fn timecode(frames: i64, fps: Rational) -> String {
    let n = cl_core::FrameRate::nominal(fps).max(1);
    let f = frames.max(0);
    let s = f / n;
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, f % n)
}

/// The rate a clip plays at; curves by their mean.
fn rate_of(m: &MediaClip, notes: &mut Notes) -> f64 {
    if m.freeze.is_some() {
        note(notes, "Freeze frames are written as normal clips");
        return 1.0;
    }
    if m.reversed {
        note(notes, "Reversed clips play forwards");
    }
    match &m.speed {
        Speed::Constant { rate, .. } => *rate,
        Speed::Curve { .. } => {
            note(notes, "Speed curves become one constant speed");
            m.speed.mean_rate()
        }
    }
}

/// Notes what of a media clip only this program knows.
fn note_looks(m: &MediaClip, transform: bool, notes: &mut Notes) {
    if !m.effects.is_empty() || m.filter.is_some() || m.adjustment != Default::default() {
        note(notes, "Effects, filters and colour are left out");
    }
    if m.mask.is_some() || !m.more_masks.is_empty() || m.chroma_key.is_some() {
        note(notes, "Masks and chroma keys are left out");
    }
    if m.animation != Default::default() {
        note(notes, "Clip animations are left out");
    }
    let v = &m.visual;
    if v.position.is_animated() || v.scale.is_animated() || v.rotation.is_animated() || v.opacity.is_animated() {
        note(notes, "Keyframes are left out");
    }
    if !transform && (*v != Default::default()) {
        note(notes, "Position, size and crop are left out");
    }
    if m.audio.volume_db.is_animated() || !m.audio.fx.is_empty() || m.audio.voice_fx.is_some() {
        note(notes, "Volume keyframes and sound effects are left out");
    }
}

fn kind_name(k: &ClipKind) -> &'static str {
    match k {
        ClipKind::Media(_) => "Media clips",
        ClipKind::Text(_) => "Texts",
        ClipKind::Sticker(_) => "Stickers",
        ClipKind::Shape(_) => "Shapes",
        ClipKind::Effect(_) => "Effect layers",
        ClipKind::Filter(_) => "Filter layers",
        ClipKind::Adjustment(_) => "Adjustment layers",
        ClipKind::Compound(_) => "Compound clips",
        ClipKind::Caption(_) => "Captions",
    }
}

/// Whether a clip on a picture track also gives sound of its own.
fn sounds(p: &Project, m: &MediaClip) -> bool {
    !m.audio.muted && p.media.get(&m.media).is_some_and(|a| a.info.has_audio)
}

fn track_name(t: &Track, i: usize) -> String {
    t.name.clone().unwrap_or_else(|| if t.is_main { "Main".into() } else { format!("{:?} {}", t.kind, i + 1) })
}

/// Frames of `t`, for formats that count whole frames.
fn frames(t: Time, fps: Rational) -> i64 {
    t.to_frame_round(fps)
}

/// The clips without those that are switched off.
fn active(t: &Track) -> impl Iterator<Item = &Clip> {
    t.clips.iter().filter(|c| c.enabled)
}

#[cfg(test)]
mod tests;
