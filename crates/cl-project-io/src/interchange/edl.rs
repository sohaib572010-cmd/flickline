//! CMX3600 edit decision list: the main track and two audio tracks.
use super::{Exported, Notes, frames, kind_name, note, note_looks, rate_of, sounds, timecode};
use cl_core::Time;
use cl_model::{Clip, ClipKind, Project, Track, TrackKind};
use std::fmt::Write as _;

/// Where the finished programme starts, as is usual.
const HOUR: i64 = 3600;

struct Event {
    channel: &'static str,
    /// `C`, or `D nnn`.
    kind: String,
    source: (i64, i64),
    record: (i64, i64),
    notes: Vec<String>,
}

pub fn edl(p: &Project) -> Exported {
    let mut notes = Notes::new();
    let mut events = Vec::new();
    let mut sound = 0;
    for t in &p.timeline.tracks {
        if t.clips.is_empty() {
            continue;
        }
        if t.is_main {
            track(p, t, None, &mut events, &mut notes);
        } else if t.kind == TrackKind::Audio && sound < 2 {
            sound += 1;
            track(p, t, Some(if sound == 1 { "A" } else { "A2" }), &mut events, &mut notes);
        } else if t.kind == TrackKind::Audio {
            note(&mut notes, "An EDL holds two audio tracks; further ones are left out");
        } else {
            note(&mut notes, "An EDL holds one picture track; layers above the main track are left out");
        }
    }
    events.sort_by_key(|e| e.record);
    let fps = p.settings.fps;
    let mut text = format!("TITLE: {}\nFCM: NON-DROP FRAME\n", p.name.replace(['\n', '\r'], " "));
    let tc = |f| timecode(f, fps);
    for (i, e) in events.iter().enumerate() {
        let _ = writeln!(
            text,
            "\n{:03}  AX       {:<5} {:<8} {} {} {} {}",
            i + 1,
            e.channel,
            e.kind,
            tc(e.source.0),
            tc(e.source.1),
            tc(e.record.0),
            tc(e.record.1)
        );
        for n in &e.notes {
            let _ = writeln!(text, "{n}");
        }
    }
    Exported { text, notes: notes.into_iter().collect() }
}

fn track(p: &Project, t: &Track, channel: Option<&'static str>, out: &mut Vec<Event>, notes: &mut Notes) {
    let fps = p.settings.fps;
    let start = HOUR * cl_core::FrameRate::nominal(fps);
    let mut before: Option<(&Clip, Time)> = None;
    for c in &t.clips {
        // A transition into this clip moves the point where it takes over.
        let lead = before.take().map(|(a, d)| (a, d.min(c.duration)));
        if let Some(tr) = &c.transition_out {
            before = Some((c, tr.duration));
        }
        let ClipKind::Media(m) = &c.kind else {
            note(notes, &format!("{} are left out", kind_name(&c.kind)));
            continue;
        };
        if !c.enabled {
            note(notes, "Switched off clips are left out");
            continue;
        }
        let Some(asset) = p.media.get(&m.media) else { continue };
        note_looks(m, false, notes);
        let rate = rate_of(m, notes);
        let from = lead.map_or(c.start, |(a, d)| {
            a.transition_out.as_ref().map_or(c.start, |tr| tr.window(c.start).0).max(c.start - d)
        });
        let to = c.transition_out.as_ref().map_or(c.end(), |tr| tr.window(c.end()).0);
        if to <= from {
            continue;
        }
        let source = |t: Time| frames((m.source_in + (t - c.start).scale_f64(rate)).max(Time::ZERO), fps);
        let channel = channel.unwrap_or(if sounds(p, m) { "AA/V" } else { "V" });
        let mut lines = Vec::new();
        let kind = if let Some((a, d)) = lead {
            let name = |c: &Clip| c.name.replace(['\n', '\r'], " ");
            // The outgoing side of a dissolve is an event without length.
            if let ClipKind::Media(am) = &a.kind {
                let r = rate_of(am, notes);
                let s = frames(am.source_in + (from - a.start).scale_f64(r), fps);
                let at = start + frames(from, fps);
                out.push(Event { channel, kind: "C".into(), source: (s, s), record: (at, at), notes: Vec::new() });
            }
            if a.transition_out.as_ref().is_some_and(|tr| !matches!(tr.kind_id.as_str(), "tr.mix")) {
                note(notes, "All transitions become dissolves");
            }
            lines.push(format!("* FROM CLIP NAME: {}", name(a)));
            lines.push(format!("* TO CLIP NAME: {}", name(c)));
            format!("D    {:03}", frames(d, fps).min(999))
        } else {
            lines.push(format!("* FROM CLIP NAME: {}", c.name.replace(['\n', '\r'], " ")));
            "C".into()
        };
        if (rate - 1.0).abs() > 1e-6 {
            let at = timecode(source(from), fps);
            lines.insert(0, format!("M2   AX       {:05.1}                {at}", rate * fps.as_f64()));
        }
        lines.push(format!("* SOURCE FILE: {}", asset.name.replace(['\n', '\r'], " ")));
        out.push(Event {
            channel,
            kind,
            source: (source(from), source(to)),
            record: (start + frames(from, fps), start + frames(to, fps)),
            notes: lines,
        });
    }
}
