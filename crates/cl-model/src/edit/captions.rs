//! Caption editing that touches text, spans, word times and timing at once.

use super::{EditError, frame, locate_unlocked, not_found, split_clip};
use crate::command::ClipTime;
use crate::spans::{TextSpan, split_spans, words};
use crate::{CaptionClip, Clip, ClipKind, Project};
use cl_core::{ClipId, Time};
use std::collections::{HashMap, HashSet};

/// Name a text clip gets from its content.
pub(super) fn text_name(content: &str) -> String {
    let line = content.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Text");
    let mut n: String = line.chars().take(32).collect();
    if line.chars().count() > 32 {
        n.push('…');
    }
    n
}

/// Whether `name` was made from `content` (also by older versions, which cut it).
pub(super) fn is_text_name(name: &str, content: &str) -> bool {
    let n = name.trim_end_matches('…').trim_end();
    n.is_empty() || matches!(n, "Text" | "Default text" | "Caption") || content.trim_start().starts_with(n)
}

fn caption_mut(c: &mut Clip) -> Result<&mut CaptionClip, EditError> {
    match &mut c.kind {
        ClipKind::Caption(k) => Ok(k),
        _ => Err(EditError::Invalid("this is not a caption".into())),
    }
}

/// Part `from..to` (scalars) of a caption, trimmed; spans and word times follow.
fn part(k: &CaptionClip, from: u32, to: u32, shift: Time) -> (String, Vec<TextSpan>, Vec<Time>) {
    let chars: Vec<char> = k.text.chars().collect();
    let (mut a, mut b) = (from as usize, (to as usize).min(chars.len()));
    while a < b && chars[a].is_whitespace() {
        a += 1;
    }
    while b > a && chars[b - 1].is_whitespace() {
        b -= 1;
    }
    let (upto, _) = split_spans(&k.spans, b as u32);
    let (_, spans) = split_spans(&upto, a as u32);
    let ws = words(&k.text);
    let times = if ws.len() == k.word_times.len() {
        let inside = |w: &std::ops::Range<u32>| (w.start as usize) < b && (w.end as usize) > a;
        ws.iter().zip(&k.word_times).filter(|(w, _)| inside(w)).map(|(_, t)| (*t - shift).max(Time::ZERO)).collect()
    } else {
        Vec::new()
    };
    (chars[a..b].iter().collect(), spans, times)
}

/// Splits a caption at a character. The cut is at `at`, or where that word is
/// spoken, or in proportion to the text.
pub(super) fn split_caption(p: &mut Project, id: ClipId, offset: u32, at: Option<Time>) -> Result<(), EditError> {
    let (ti, ci) = locate_unlocked(p, id)?;
    let mut c = p.timeline.tracks[ti].clips[ci].clone();
    let fr = frame(p);
    let (start, dur) = (c.start, c.duration);
    let k = caption_mut(&mut c)?.clone();
    let len = k.text.chars().count() as u32;
    let (left, right) = (part(&k, 0, offset, Time::ZERO).0, part(&k, offset, len, Time::ZERO).0);
    if left.is_empty() || right.is_empty() {
        return Err(EditError::NoOp);
    }
    if dur.0 < 2 * fr.0 {
        return Err(EditError::Invalid("the caption is too short to split".into()));
    }
    let spoken = || {
        let ws = words(&k.text);
        let i = ws.iter().position(|w| w.start >= offset)?;
        (ws.len() == k.word_times.len()).then(|| start + k.word_times[i])
    };
    let cut = at
        .or_else(spoken)
        .unwrap_or_else(|| start + Time((dur.0 as f64 * f64::from(offset) / f64::from(len.max(1))) as i64))
        .clamp(start + fr, start + dur - fr)
        .snap_to_frame(p.settings.fps);
    let (mut a, mut b) = split_clip(&c, cut);
    let named = is_text_name(&c.name, &k.text);
    for (clip, from, to, shift) in [(&mut a, 0, offset, Time::ZERO), (&mut b, offset, len, cut - start)] {
        let (text, spans, times) = part(&k, from, to, shift);
        if named {
            clip.name = text_name(&text);
        }
        let n = caption_mut(clip)?;
        (n.text, n.spans, n.word_times) = (text, spans, times);
    }
    let track = &mut p.timeline.tracks[ti];
    track.clips[ci] = a;
    track.clips.insert(ci + 1, b);
    Ok(())
}

/// Joins captions of one track into the first of them.
pub(super) fn merge_captions(p: &mut Project, ids: &[ClipId]) -> Result<(), EditError> {
    let (ti, _) = locate_unlocked(p, *ids.first().ok_or(EditError::NoOp)?)?;
    let mut parts: Vec<Clip> = p.timeline.tracks[ti].clips.iter().filter(|c| ids.contains(&c.id)).cloned().collect();
    if parts.len() != ids.len() {
        return Err(EditError::Invalid("the captions must be on the same track".into()));
    }
    if parts.len() < 2 {
        return Err(EditError::NoOp);
    }
    let end = parts.iter().map(Clip::end).max().unwrap_or(Time::ZERO);
    let mut out = parts.remove(0);
    if p.timeline.tracks[ti].clips.iter().any(|c| !ids.contains(&c.id) && c.start >= out.start && c.start < end) {
        return Err(EditError::Invalid("only neighbouring captions can be merged".into()));
    }
    let start = out.start;
    let named = is_text_name(&out.name, out.text_content().unwrap_or_default());
    let k = caption_mut(&mut out)?;
    let mut timed = words(&k.text).len() == k.word_times.len();
    for c in &mut parts {
        let from = c.start - start;
        let n = caption_mut(c)?.clone();
        timed &= words(&n.text).len() == n.word_times.len();
        let glue = !k.text.is_empty() && !k.text.ends_with(char::is_whitespace);
        if glue {
            k.text.push(' ');
        }
        let by = k.text.chars().count() as u32;
        k.text.push_str(&n.text);
        k.spans.extend(n.spans.into_iter().map(|s| TextSpan { start: s.start + by, end: s.end + by, ..s }));
        k.word_times.extend(n.word_times.into_iter().map(|t| t + from));
    }
    if !timed {
        k.word_times.clear();
    }
    if named {
        out.name = text_name(out.text_content().unwrap_or_default());
    }
    out.duration = end - start;
    out.transition_out = None;
    let track = &mut p.timeline.tracks[ti];
    track.clips.retain(|c| c.id == out.id || !ids.contains(&c.id));
    let slot = track.clips.iter_mut().find(|c| c.id == out.id).ok_or_else(|| not_found("clip", out.id))?;
    *slot = out;
    Ok(())
}

pub(super) fn set_times(p: &mut Project, items: &[ClipTime]) -> Result<(), EditError> {
    let (fps, fr) = (p.settings.fps, frame(p));
    let mut touched = HashSet::new();
    let at: HashMap<ClipId, &ClipTime> = items.iter().map(|i| (i.id, i)).collect();
    let mut found = 0;
    for (ti, track) in p.timeline.tracks.iter_mut().enumerate() {
        for c in &mut track.clips {
            let Some(i) = at.get(&c.id) else { continue };
            if track.locked {
                return Err(EditError::Locked);
            }
            if track.is_main || matches!(c.kind, ClipKind::Media(_) | ClipKind::Compound(_)) {
                return Err(EditError::Invalid("only captions, texts and overlays can be retimed".into()));
            }
            found += 1;
            let start = i.start.max(Time::ZERO).snap_to_frame(fps);
            let end = (i.start + i.duration).snap_to_frame(fps).max(start + fr);
            (c.start, c.duration) = (start, end - start);
            touched.insert(ti);
        }
    }
    if found != at.len() {
        return Err(EditError::Invalid("a clip no longer exists".into()));
    }
    for ti in touched {
        let clips = &mut p.timeline.tracks[ti].clips;
        clips.sort_by_key(|c| c.start);
        if clips.windows(2).any(|w| w[0].end() > w[1].start) {
            return Err(EditError::Invalid("the clips would overlap".into()));
        }
    }
    Ok(())
}
