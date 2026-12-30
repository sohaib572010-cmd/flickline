//! `OpenTimelineIO` JSON. Everything this program knows about a clip travels in
//! its metadata, so a file written here comes back complete; other programs
//! read cuts, gaps, speeds, transitions and markers.
use super::{Exported, Notes, file_url, kind_name, note, path_of, rate_of, sounds, track_name};
use crate::{IoError, Result};
use cl_core::{ClipId, ClipLinkId, MarkerId, MediaId, Rational, Time, TimeRange, TrackId};
use cl_model::{
    Clip, ClipKind, CompoundClip, Marker, MediaAsset, MediaClip, MediaKind, MediaStatus, Project, ProjectSettings,
    Speed, Timeline, Track, TrackKind, Transition, TransitionAlign,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const OWN: &str = "flickline";
/// Deeper nesting is not followed.
const MAX_DEPTH: usize = 8;

// ---------------------------------------------------------------- writing

struct Writer<'a> {
    p: &'a Project,
    fps: Rational,
    notes: Notes,
}

impl Writer<'_> {
    fn time(&self, t: Time) -> Value {
        let v = t.as_secs_f64() * self.fps.as_f64();
        json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": self.fps.as_f64(), "value": (v * 1e6).round() / 1e6 })
    }

    fn range(&self, start: Time, duration: Time) -> Value {
        json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": self.time(start), "duration": self.time(duration) })
    }

    fn markers(&self, list: &[Marker], shift: Time) -> Vec<Value> {
        list.iter()
            .map(|m| {
                json!({
                    "OTIO_SCHEMA": "Marker.2",
                    "name": m.label,
                    "color": "RED",
                    "comment": m.note,
                    "marked_range": self.range(m.time + shift, m.duration),
                    "metadata": { OWN: m },
                })
            })
            .collect()
    }

    fn clip(&mut self, c: &Clip) -> Value {
        let mut start = Time::ZERO;
        let mut effects = Vec::new();
        let mut own = serde_json::to_value(c).unwrap_or_default();
        let media = match &c.kind {
            ClipKind::Media(m) => {
                start = m.source_in;
                let rate = rate_of(m, &mut self.notes);
                if (rate - 1.0).abs() > 1e-9 {
                    effects.push(json!({
                        "OTIO_SCHEMA": "LinearTimeWarp.1",
                        "name": "Speed",
                        "effect_name": "LinearTimeWarp",
                        "time_scalar": if m.reversed { -rate } else { rate },
                    }));
                }
                match self.p.media.get(&m.media) {
                    Some(a) => json!({
                        "OTIO_SCHEMA": "ExternalReference.1",
                        "name": a.name,
                        "target_url": file_url(&a.path),
                        "available_range": self.range(Time::ZERO, a.default_duration()),
                        "metadata": { OWN: a },
                    }),
                    None => json!({ "OTIO_SCHEMA": "MissingReference.1" }),
                }
            }
            ClipKind::Compound(k) => {
                let mut stack = self.stack(&k.timeline, &c.name);
                // The inside is written once, as the stack itself.
                if let Some(t) = own.pointer_mut("/kind/timeline") {
                    *t = json!({ "tracks": [] });
                }
                stack["source_range"] = self.range(k.source_in, c.duration);
                stack["metadata"] = json!({ OWN: { "clip": own } });
                return stack;
            }
            k => {
                note(
                    &mut self.notes,
                    &format!("{} are kept for Flickline; other programs show them empty", kind_name(k)),
                );
                json!({ "OTIO_SCHEMA": "MissingReference.1", "name": kind_name(k) })
            }
        };
        json!({
            "OTIO_SCHEMA": "Clip.2",
            "name": c.name,
            "enabled": c.enabled,
            "source_range": self.range(start, c.duration),
            "media_references": { "DEFAULT_MEDIA": media },
            "active_media_reference_key": "DEFAULT_MEDIA",
            "effects": effects,
            "markers": self.markers(&c.markers, start),
            "metadata": { OWN: { "clip": own } },
        })
    }

    fn track(&mut self, t: &Track, i: usize) -> Value {
        let mut children = Vec::new();
        let mut at = Time::ZERO;
        for c in &t.clips {
            if c.start > at {
                children.push(json!({ "OTIO_SCHEMA": "Gap.1", "source_range": self.range(Time::ZERO, c.start - at) }));
            }
            at = c.end();
            children.push(self.clip(c));
            if let Some(tr) = &c.transition_out {
                let (from, to) = tr.window(at);
                if tr.kind_id != "tr.mix" {
                    note(&mut self.notes, "Other programs show all transitions as dissolves");
                }
                children.push(json!({
                    "OTIO_SCHEMA": "Transition.1",
                    "name": tr.kind_id,
                    "transition_type": "SMPTE_Dissolve",
                    "in_offset": self.time(at - from),
                    "out_offset": self.time(to - at),
                    "metadata": { OWN: { "transition": tr } },
                }));
            }
        }
        let mut own = serde_json::to_value(t).unwrap_or_default();
        own["clips"] = json!([]);
        json!({
            "OTIO_SCHEMA": "Track.1",
            "name": track_name(t, i),
            "kind": if t.kind == TrackKind::Audio { "Audio" } else { "Video" },
            "enabled": !(t.hidden || t.muted && t.kind == TrackKind::Audio),
            "children": children,
            "metadata": { OWN: { "track": own } },
        })
    }

    /// Sound of the clips on a picture track. Other programs look for it on a
    /// track of its own; here it is part of the clip.
    fn sound_of(&mut self, t: &Track) -> Option<Value> {
        let heard = |c: &Clip| c.enabled && matches!(&c.kind, ClipKind::Media(m) if sounds(self.p, m));
        if t.muted || !t.clips.iter().any(heard) {
            return None;
        }
        let mut children = Vec::new();
        let mut at = Time::ZERO;
        for c in t.clips.iter().filter(|c| heard(c)).collect::<Vec<_>>() {
            if c.start > at {
                children.push(json!({ "OTIO_SCHEMA": "Gap.1", "source_range": self.range(Time::ZERO, c.start - at) }));
            }
            at = c.end();
            let mut v = self.clip(c);
            v["metadata"] = json!({});
            v["markers"] = json!([]);
            children.push(v);
        }
        Some(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": "Sound of the picture track",
            "kind": "Audio",
            "children": children,
            "metadata": { OWN: { "embedded": true } },
        }))
    }

    /// Tracks from the bottom up, sound after pictures.
    fn stack(&mut self, tl: &Timeline, name: &str) -> Value {
        let mut children = Vec::new();
        let mut sound = Vec::new();
        for (i, t) in tl.tracks.iter().enumerate().rev().filter(|(_, t)| t.kind != TrackKind::Audio) {
            children.push(self.track(t, i));
            sound.extend(self.sound_of(t));
        }
        children.extend(sound);
        for (i, t) in tl.tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Audio) {
            children.push(self.track(t, i));
        }
        json!({
            "OTIO_SCHEMA": "Stack.1",
            "name": name,
            "children": children,
            "markers": self.markers(&tl.markers, Time::ZERO),
        })
    }
}

pub fn to_otio(p: &Project) -> Exported {
    let mut w = Writer { p, fps: p.settings.fps, notes: Notes::new() };
    let stack = w.stack(&p.timeline, "tracks");
    let doc = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": p.name,
        "global_start_time": null,
        "tracks": stack,
        "metadata": { OWN: { "settings": p.settings, "groups": p.timeline.groups, "multicam": p.timeline.multicam } },
    });
    let text = serde_json::to_string_pretty(&doc).unwrap_or_default();
    Exported { text, notes: w.notes.into_iter().collect() }
}

// ---------------------------------------------------------------- reading

/// A read timeline. Files are still to be looked at: only their paths are
/// known for sure.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub project: Project,
    pub notes: Vec<String>,
}

struct Reader {
    fps: Rational,
    media: HashMap<String, MediaId>,
    assets: Vec<MediaAsset>,
    clips: HashSet<ClipId>,
    tracks: HashSet<TrackId>,
    notes: Notes,
}

fn own<T: serde::de::DeserializeOwned>(v: &Value, key: &str) -> Option<T> {
    serde_json::from_value(v.pointer(&format!("/metadata/{OWN}/{key}"))?.clone()).ok()
}

fn schema(v: &Value) -> &str {
    v["OTIO_SCHEMA"].as_str().and_then(|s| s.split('.').next()).unwrap_or("")
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

impl Reader {
    fn time(&self, v: &Value) -> Option<Time> {
        let (value, rate) = (v["value"].as_f64()?, v["rate"].as_f64()?);
        if !(value.is_finite() && rate.is_finite() && rate > 0.0 && (value / rate).abs() < 1e7) {
            return None;
        }
        let t = Time::from_secs_f64(value / rate);
        // Undoes what decimals lost.
        let snapped = t.snap_to_frame(self.fps);
        Some(if (t - snapped).abs() < Time::from_secs_f64(2e-5) { snapped } else { t })
    }

    fn range(&self, v: &Value) -> Option<TimeRange> {
        Some(TimeRange::new(self.time(&v["start_time"])?, self.time(&v["duration"])?.max(Time::ZERO)))
    }

    fn asset(&mut self, r: &Value) -> Option<MediaId> {
        let url = r["target_url"].as_str()?;
        let path = path_of(url);
        if let Some(id) = self.media.get(&path) {
            return Some(*id);
        }
        let known: Option<MediaAsset> = serde_json::from_value(r["metadata"][OWN].clone()).ok();
        let a = known.unwrap_or_else(|| {
            let kind = kind_by_name(&path);
            let mut info = cl_model::ProbeInfo {
                duration: self.range(&r["available_range"]).map_or(Time::ZERO, |x| x.end()),
                has_video: kind != MediaKind::Audio,
                has_audio: matches!(kind, MediaKind::Audio | MediaKind::Video),
                ..Default::default()
            };
            if kind == MediaKind::Image {
                info.duration = Time::ZERO;
            }
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            MediaAsset {
                id: MediaId::new(),
                name,
                path: path.clone(),
                rel_path: None,
                kind,
                info,
                content_hash: String::new(),
                status: MediaStatus::Missing,
                proxy: Default::default(),
                bin: None,
                label: None,
                marks: None,
                subclips: Vec::new(),
            }
        });
        let id = a.id;
        self.media.insert(path, id);
        self.assets.push(a);
        Some(id)
    }

    fn markers(&self, v: &Value, shift: Time) -> Vec<Marker> {
        list(&v["markers"])
            .iter()
            .filter_map(|m| {
                let r = self.range(&m["marked_range"])?;
                let mut out: Marker = serde_json::from_value(m["metadata"][OWN].clone()).unwrap_or_else(|_| Marker {
                    id: MarkerId::new(),
                    time: Time::ZERO,
                    color: "#ff5a5f".into(),
                    label: m["name"].as_str().unwrap_or("").into(),
                    duration: r.duration,
                    note: m["comment"].as_str().unwrap_or("").into(),
                });
                out.time = (r.start - shift).max(Time::ZERO);
                Some(out)
            })
            .collect()
    }

    /// A clip of `Clip.*` or a nested timeline; `None` leaves its place empty.
    fn clip(&mut self, v: &Value, start: Time, audio: bool, depth: usize) -> (Time, Option<Clip>) {
        let refs = &v["media_references"];
        let key = v["active_media_reference_key"].as_str().unwrap_or("DEFAULT_MEDIA");
        let media = if refs.is_object() { &refs[key] } else { &v["media_reference"] };
        let range = self.range(&v["source_range"]).or_else(|| self.range(&media["available_range"]));
        let known: Option<Clip> = own(v, "clip");
        let nested = matches!(schema(v), "Stack" | "Track");
        let inner = if nested && depth < MAX_DEPTH { Some(self.timeline(v, depth + 1)) } else { None };
        let Some(range) = range.or_else(|| inner.as_ref().map(|t| TimeRange::new(Time::ZERO, t.duration()))) else {
            return (Time::ZERO, None);
        };
        if range.duration <= Time::ZERO {
            return (Time::ZERO, None);
        }
        let name = v["name"].as_str().unwrap_or("").to_owned();
        let mut speed = 1.0;
        for e in list(&v["effects"]) {
            match schema(e) {
                "LinearTimeWarp" => speed = e["time_scalar"].as_f64().filter(|s| s.is_finite()).unwrap_or(1.0),
                "FreezeFrame" => speed = 0.0,
                _ if known.is_none() => note(&mut self.notes, "Effects of other programs are left out"),
                _ => {}
            }
        }
        let mut clip = match (known, inner) {
            (Some(mut c), inner) => {
                match (&mut c.kind, inner) {
                    (ClipKind::Compound(k), Some(t)) => {
                        *k.timeline = t;
                        k.source_in = range.start;
                    }
                    (ClipKind::Media(m), _) => {
                        let Some(id) = self.asset(media) else { return (range.duration, None) };
                        m.media = id;
                        m.source_in = range.start.max(Time::ZERO);
                    }
                    _ => {}
                }
                c
            }
            (None, Some(t)) => {
                if audio {
                    note(&mut self.notes, "Nested timelines on audio tracks are left out");
                    return (range.duration, None);
                }
                let mut k = CompoundClip::new(t);
                k.source_in = range.start.max(Time::ZERO);
                Clip::new(name, start, range.duration, ClipKind::Compound(k))
            }
            (None, None) => {
                let Some(id) = self.asset(media) else {
                    note(&mut self.notes, "Clips without a file are left out");
                    return (range.duration, None);
                };
                let mut m = MediaClip::new(id);
                m.source_in = range.start.max(Time::ZERO);
                m.audio_only = audio && self.assets.iter().any(|a| a.id == id && a.kind != MediaKind::Audio);
                if speed == 0.0 {
                    m.freeze = Some(m.source_in);
                } else {
                    m.reversed = speed < 0.0;
                    m.speed = Speed::constant(speed.abs().clamp(0.05, 100.0));
                }
                Clip::new(name, start, range.duration, ClipKind::Media(m))
            }
        };
        if !self.clips.insert(clip.id) {
            clip.id = ClipId::new();
            clip.link = None;
            self.clips.insert(clip.id);
        }
        clip.start = start;
        clip.duration = range.duration;
        clip.transition_out = None;
        clip.enabled = v["enabled"].as_bool().unwrap_or(true);
        clip.markers = self.markers(v, range.start);
        (range.duration, Some(clip))
    }

    fn track(&mut self, v: &Value, depth: usize) -> Track {
        let audio = v["kind"].as_str() == Some("Audio");
        let mut t: Track = own(v, "track").unwrap_or_else(|| Track {
            name: v["name"].as_str().filter(|s| !s.is_empty()).map(Into::into),
            hidden: !audio && v["enabled"].as_bool() == Some(false),
            muted: audio && v["enabled"].as_bool() == Some(false),
            ..Track::new(if audio { TrackKind::Audio } else { TrackKind::Video })
        });
        if !self.tracks.insert(t.id) {
            t.id = TrackId::new();
            self.tracks.insert(t.id);
        }
        t.clips.clear();
        let mut at = Time::ZERO;
        for x in list(&v["children"]) {
            match schema(x) {
                "Gap" => at += self.range(&x["source_range"]).map_or(Time::ZERO, |r| r.duration),
                "Transition" => {
                    let before = self.time(&x["in_offset"]).unwrap_or_default();
                    let after = self.time(&x["out_offset"]).unwrap_or_default();
                    // Fades from or to nothing have no cut to lie on.
                    let Some(last) = t.clips.last_mut().filter(|c| c.end() == at) else {
                        note(&mut self.notes, "Transitions at the edge of a gap are left out");
                        continue;
                    };
                    let name = x["name"].as_str().unwrap_or("");
                    let ok = name.starts_with("tr.") || name.starts_with("audio.");
                    let kind = if ok {
                        name
                    } else if audio {
                        "audio.equalPower"
                    } else {
                        "tr.mix"
                    };
                    let mut tr: Transition = own(x, "transition").unwrap_or_else(|| Transition::new(kind, Time::ZERO));
                    tr.duration = before + after;
                    tr.align = if before == Time::ZERO {
                        TransitionAlign::Start
                    } else if after == Time::ZERO {
                        TransitionAlign::End
                    } else {
                        TransitionAlign::Center
                    };
                    last.transition_out = Some(tr);
                }
                "Clip" | "Stack" | "Track" => {
                    let (d, c) = self.clip(x, at, audio, depth);
                    if let Some(c) = c {
                        if t.accepts(&c.kind) {
                            t.clips.push(c);
                        } else {
                            note(&mut self.notes, "Clips on a track of another kind are left out");
                        }
                    }
                    at += d;
                }
                _ => note(&mut self.notes, "Unknown items are left out"),
            }
        }
        // A transition needs its second clip, and room on both.
        for i in 0..t.clips.len() {
            let Some(tr) = &t.clips[i].transition_out else { continue };
            let room =
                t.clips.get(i + 1).filter(|n| n.start == t.clips[i].end()).map(|n| n.duration.min(t.clips[i].duration));
            let d = room.map_or(Time::ZERO, |r| r.min(tr.duration));
            if d <= Time::ZERO {
                note(&mut self.notes, "Transitions at the edge of a gap are left out");
                t.clips[i].transition_out = None;
            } else if let Some(tr) = &mut t.clips[i].transition_out {
                tr.duration = d;
            }
        }
        t
    }

    fn timeline(&mut self, stack: &Value, depth: usize) -> Timeline {
        let mut tl = Timeline::default();
        // A lone track may stand for a stack.
        let single = [stack.clone()];
        let children = if schema(stack) == "Track" { &single[..] } else { list(&stack["children"]) };
        // (track, written by another program)
        let (mut pictures, mut sound) = (Vec::new(), Vec::new());
        for v in children {
            if v.pointer(&format!("/metadata/{OWN}/embedded")).is_some() {
                continue;
            }
            let foreign = v.pointer(&format!("/metadata/{OWN}")).is_none();
            let t = if schema(v) == "Track" {
                self.track(v, depth)
            } else {
                // Clips may lie in a stack without a track around them.
                self.track(&json!({ "OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [v] }), depth)
            };
            if t.kind == TrackKind::Audio { sound.push((t, foreign)) } else { pictures.push((t, foreign)) }
        }
        // Programs that keep sound on tracks of its own do not mean the
        // pictures to sound as well.
        if sound.iter().any(|(_, foreign)| *foreign) {
            for (t, _) in pictures.iter_mut().filter(|(_, foreign)| *foreign) {
                for c in &mut t.clips {
                    let twin = sound.iter_mut().flat_map(|(t, _)| &mut t.clips).find(|s| {
                        s.link.is_none()
                            && s.start == c.start
                            && s.duration == c.duration
                            && matches!((&s.kind, &c.kind), (ClipKind::Media(a), ClipKind::Media(b)) if a.media == b.media)
                    });
                    if let ClipKind::Media(m) = &mut c.kind {
                        m.audio.muted = true;
                    }
                    if let Some(s) = twin {
                        let link = ClipLinkId::new();
                        s.link = Some(link);
                        c.link = Some(link);
                    }
                }
            }
        }
        tl.tracks = pictures.into_iter().rev().chain(sound).map(|(t, _)| t).collect();
        // The lowest picture track carries the others.
        let main = tl.main_index().or_else(|| tl.tracks.iter().rposition(|t| t.kind == TrackKind::Video));
        if let Some(m) = main {
            for (i, t) in tl.tracks.iter_mut().enumerate() {
                t.is_main = i == m;
            }
        } else {
            let at = tl.tracks.iter().position(|t| t.kind == TrackKind::Audio).unwrap_or(tl.tracks.len());
            tl.tracks.insert(at, Track::main());
        }
        tl.markers = self.markers(stack, Time::ZERO);
        let mut seen = HashSet::new();
        for m in &mut tl.markers {
            if !seen.insert(m.id) {
                m.id = MarkerId::new();
            }
        }
        tl
    }
}

fn kind_by_name(path: &str) -> MediaKind {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" | "aif" | "aiff" | "wma" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "avif" => MediaKind::Image,
        "gif" => MediaKind::AnimatedImage,
        _ => MediaKind::Video,
    }
}

/// The first rate a clip or gap is measured in.
fn first_rate(v: &Value) -> Option<f64> {
    if let Some(r) = v.pointer("/source_range/duration/rate").and_then(Value::as_f64) {
        return (r > 0.0).then_some(r);
    }
    list(&v["children"]).iter().find_map(first_rate)
}

pub fn from_otio(text: &str) -> Result<Imported> {
    let bad = |msg: String| IoError::Format { path: "OpenTimelineIO".into(), msg };
    let mut doc: Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
    // A collection holds several timelines; the first one is taken.
    let mut notes = Notes::new();
    if schema(&doc) == "SerializableCollection" {
        let all = list(&doc["children"]);
        if all.iter().filter(|x| schema(x) == "Timeline").count() > 1 {
            note(&mut notes, "The file holds several timelines; the first one was read");
        }
        doc = all.iter().find(|x| schema(x) == "Timeline").cloned().unwrap_or_default();
    }
    if schema(&doc) != "Timeline" {
        return Err(bad("this is not an OpenTimelineIO timeline".into()));
    }
    let stack = &doc["tracks"];
    let settings: Option<ProjectSettings> = own(&doc, "settings");
    let mut p = cl_model::new_project(doc["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Imported timeline"));
    match settings {
        Some(s) => p.settings = s,
        None => {
            if let Some(rate) = first_rate(stack).filter(|r| (1.0..=240.0).contains(r)) {
                p.settings.fps = Rational::approximate(rate, 1001);
            }
        }
    }
    let mut r = Reader {
        fps: p.settings.fps,
        media: HashMap::new(),
        assets: Vec::new(),
        clips: HashSet::new(),
        tracks: HashSet::new(),
        notes,
    };
    p.timeline = r.timeline(stack, 0);
    p.media = r.assets.into_iter().map(|a| (a.id, a)).collect();
    if let Some(g) = own::<Vec<cl_model::MulticamGroup>>(&doc, "multicam") {
        p.timeline.multicam = g;
        // Angles that no clip shows any more have no file here.
        for m in &p.timeline.multicam {
            if m.angles.iter().any(|a| !p.media.contains_key(&a.media)) {
                r.notes.insert("Unused camera angles are left out".into());
            }
        }
    }
    let ids: HashSet<ClipId> = p.timeline.clips().map(|c| c.id).collect();
    if let Some(mut groups) = own::<Vec<cl_model::ClipGroup>>(&doc, "groups") {
        for g in &mut groups {
            g.clips.retain(|c| ids.contains(c));
        }
        groups.retain(|g| g.clips.len() > 1);
        p.timeline.groups = groups;
    }
    let main: HashSet<ClipId> =
        p.timeline.tracks.iter().filter(|t| t.is_main).flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
    let mut gapless = true;
    for t in &mut p.timeline.tracks {
        let mut at = Time::ZERO;
        for c in &mut t.clips {
            if c.attached_to.is_some_and(|a| !main.contains(&a)) {
                c.attached_to = None;
            }
            gapless &= !t.is_main || c.start == at;
            at = c.end();
        }
    }
    if !gapless {
        // The magnet would close the gaps with the first edit.
        p.settings.edit.magnet = false;
    }
    let wrong = cl_model::validate(&p);
    if let Some(first) = wrong.first() {
        return Err(bad(format!("the timeline does not fit together: {first}")));
    }
    Ok(Imported { project: p, notes: r.notes.into_iter().collect() })
}
