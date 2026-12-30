//! Caption files: SRT, WebVTT, LRC and ASS/SSA to cues and back. Markup turns
//! into text spans and spoken-word timestamps into word times.

use crate::spans::{SpanStyle, TextSpan, normalize_spans, words};
use cl_core::{Color, Time};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start: Time,
    pub end: Time,
    pub text: String,
    #[serde(default)]
    pub spans: Vec<TextSpan>,
    /// Start of each word relative to the cue; empty = unknown.
    #[serde(default)]
    pub word_times: Vec<Time>,
    /// Place on screen as on a number pad (8 = top centre), if the file says so.
    #[serde(default)]
    pub align: Option<u8>,
}

/// A non-fatal problem found while importing a caption file (1-based line numbers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CaptionWarning {
    pub lines: Vec<u32>,
    pub msg: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Captions {
    pub cues: Vec<Cue>,
    pub warnings: Vec<CaptionWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("caption parse error at line {line}: {msg}")]
pub struct CaptionError {
    pub line: usize,
    pub msg: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum CaptionFormat {
    Srt,
    Vtt,
    Lrc,
    /// ASS and SSA; import only.
    Ass,
}

impl CaptionFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "lrc" => Some(Self::Lrc),
            "ass" | "ssa" => Some(Self::Ass),
            _ => None,
        }
    }
}

type Result<T, E = CaptionError> = std::result::Result<T, E>;

fn parse_ts(s: &str, line: usize) -> Result<Time> {
    let err = || CaptionError { line, msg: format!("bad timestamp `{s}`") };
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (h.parse::<i64>().map_err(|_| err())?, m.parse::<i64>().map_err(|_| err())?, *s),
        [m, s] => (0, m.parse::<i64>().map_err(|_| err())?, *s),
        _ => return Err(err()),
    };
    let secs: f64 = sec.parse().map_err(|_| err())?;
    if !(0.0..60.0).contains(&secs) || !(0..60).contains(&m) || h < 0 {
        return Err(err());
    }
    Ok(Time::from_secs(h * 3600 + m * 60) + Time::from_secs_f64(secs))
}

fn split_ms(t: Time) -> (i64, i64, i64, i64) {
    let ms = (t.as_secs_f64() * 1000.0).round().max(0.0) as i64;
    (ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

fn fmt_srt(t: Time) -> String {
    let (h, m, s, ms) = split_ms(t);
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

fn fmt_vtt(t: Time) -> String {
    let (h, m, s, ms) = split_ms(t);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Parses `l` as a cue timing line (`start --> end [settings]`), if it is one.
fn timing_line(l: &str, line: usize) -> Option<(Time, Time)> {
    let (a, b) = l.split_once("-->")?;
    let b = b.split_whitespace().next()?;
    Some((parse_ts(a, line).ok()?, parse_ts(b, line).ok()?))
}

fn parse_blocks(text: &str, vtt: bool, warnings: &mut Vec<CaptionWarning>) -> Result<Vec<Cue>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    if vtt {
        match lines.peek() {
            Some((_, l)) if l.trim_start_matches('\u{feff}').starts_with("WEBVTT") => {
                lines.next();
            }
            _ => return Err(CaptionError { line: 1, msg: "missing WEBVTT header".into() }),
        }
    }
    while let Some((i, line)) = lines.next() {
        let line = line.trim_start_matches('\u{feff}');
        if !line.contains("-->") {
            // Skip indices, NOTE/STYLE blocks and blank lines.
            if vtt && (line.starts_with("NOTE") || line.starts_with("STYLE") || line.starts_with("REGION")) {
                for (_, l) in lines.by_ref() {
                    if l.trim().is_empty() {
                        break;
                    }
                }
            }
            continue;
        }
        let mut it = line.splitn(2, "-->");
        let a = it.next().unwrap_or_default();
        let b = it.next().unwrap_or_default().split_whitespace().next().unwrap_or_default();
        let start = parse_ts(a, i + 1)?;
        let end = parse_ts(b, i + 1)?;
        let mut body: Vec<&str> = Vec::new();
        while let Some(&(j, l)) = lines.peek() {
            if l.trim().is_empty() {
                break;
            }
            // A timing line inside a cue body means the blank separator before the
            // next cue is missing: end this cue here and drop the stray index line.
            if timing_line(l, j + 1).is_some() {
                let mut at = vec![j as u32 + 1];
                if body.last().is_some_and(|b| !b.is_empty() && b.trim().bytes().all(|c| c.is_ascii_digit())) {
                    body.pop();
                    at.insert(0, j as u32);
                }
                let what = if at.len() == 2 { "index/timing lines" } else { "timing line" };
                let nums = at.iter().map(ToString::to_string).collect::<Vec<_>>().join("/");
                warnings.push(CaptionWarning {
                    msg: format!("missing blank line before cue at line {nums} ({what}); split into a new cue"),
                    lines: at,
                });
                break;
            }
            body.push(l);
            lines.next();
        }
        if end > start {
            let text = body.join("\n");
            cues.push(if vtt { vtt_text(&text).cue(start, end) } else { srt_text(&text).cue(start, end) });
        }
    }
    cues.sort_by_key(|c| c.start);
    Ok(cues)
}

fn parse_lrc(text: &str, default_last: Time) -> Result<Vec<Cue>> {
    let mut stamps: Vec<(Time, String)> = Vec::new();
    let mut offset_ms = 0i64;
    for (i, raw) in text.lines().enumerate() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = &stripped[end + 1..];
            if let Some(v) = tag.strip_prefix("offset:") {
                offset_ms = v.trim().parse().unwrap_or(0);
            } else if tag.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                times.push(parse_ts(tag, i + 1)?);
            }
        }
        for t in times {
            stamps.push((t - Time::from_millis(offset_ms), rest.trim().to_owned()));
        }
    }
    stamps.sort_by_key(|(t, _)| *t);
    let mut cues = Vec::new();
    for (k, (t, txt)) in stamps.iter().enumerate() {
        let end = stamps.get(k + 1).map_or(*t + default_last, |(n, _)| *n);
        if !txt.is_empty() && end > *t {
            let start = (*t).max(Time::ZERO);
            let shift = Time::from_millis(offset_ms);
            cues.push(tagged(txt, false, shift).cue(start, end));
        }
    }
    Ok(cues)
}

/// Text being put together from marked-up source.
#[derive(Default)]
struct Rich {
    text: String,
    len: u32,
    spans: Vec<TextSpan>,
    /// Character → absolute time of the word starting there.
    marks: Vec<(u32, Time)>,
    align: Option<u8>,
}

impl Rich {
    fn push(&mut self, c: char, style: &SpanStyle) {
        self.text.push(c);
        self.len += 1;
        if style.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some(s) if s.end + 1 == self.len && s.style == *style => s.end = self.len,
            _ => self.spans.push(TextSpan { start: self.len - 1, end: self.len, style: style.clone() }),
        }
    }

    fn cue(mut self, start: Time, end: Time) -> Cue {
        // Surrounding blanks go, offsets follow.
        let lead = self.text.chars().take_while(|c| c.is_whitespace()).count() as u32;
        let trimmed = self.text.trim().to_owned();
        self.text = trimmed;
        for s in &mut self.spans {
            (s.start, s.end) = (s.start.saturating_sub(lead), s.end.saturating_sub(lead));
        }
        normalize_spans(self.text.chars().count() as u32, &mut self.spans);
        let marks: Vec<_> = self.marks.iter().map(|(at, t)| (at.saturating_sub(lead), *t)).collect();
        let word_times = word_times(&self.text, &marks, start, end);
        Cue { start, end, text: self.text, spans: self.spans, word_times, align: self.align }
    }
}

/// Times of all words from the marked ones; words between marks share the gap.
fn word_times(text: &str, marks: &[(u32, Time)], start: Time, end: Time) -> Vec<Time> {
    if marks.is_empty() {
        return Vec::new();
    }
    let ws = words(text);
    let mut prev = 0;
    let known: Vec<Option<Time>> = ws
        .iter()
        .map(|w| {
            let t = marks.iter().filter(|(at, _)| *at >= prev && *at <= w.start).map(|(_, t)| *t).next_back();
            prev = w.start + 1;
            t
        })
        .collect();
    let mut out = Vec::with_capacity(ws.len());
    let (mut i, mut from) = (0, start);
    while i < known.len() {
        if let Some(t) = known[i] {
            from = t.clamp(start, end);
            out.push(from - start);
            i += 1;
            continue;
        }
        let next = (i..known.len()).find(|k| known[*k].is_some());
        let to = next.and_then(|k| known[k]).unwrap_or(end).clamp(from, end);
        let n = next.unwrap_or(known.len()) - i;
        // The word before the gap takes its share too; at the start there is none.
        let lead = usize::from(i > 0);
        for k in 0..n {
            let part = (to - from).0 * (k + lead) as i64 / (n + lead) as i64;
            out.push(from + Time(part) - start);
        }
        i += n;
    }
    out
}

fn named_color(s: &str) -> Option<Color> {
    let rgb = |v: u32| Color {
        r: ((v >> 16) & 255) as f32 / 255.0,
        g: ((v >> 8) & 255) as f32 / 255.0,
        b: (v & 255) as f32 / 255.0,
        a: 1.0,
    };
    let s = s.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        return u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).map(rgb);
    }
    Some(rgb(match s.as_str() {
        "white" => 0xff_ffff,
        "black" => 0,
        "red" => 0xff_0000,
        "lime" => 0x00_ff00,
        "green" => 0x00_8000,
        "blue" => 0x00_00ff,
        "yellow" => 0xff_ff00,
        "cyan" | "aqua" => 0x00_ffff,
        "magenta" | "fuchsia" => 0xff_00ff,
        "orange" => 0xff_a500,
        "gray" | "grey" => 0x80_8080,
        "pink" => 0xff_c0cb,
        "purple" => 0x80_0080,
        _ => return None,
    }))
}

/// `<b>`-style markup; `entities` also decodes `&amp;` and friends.
fn tagged(src: &str, entities: bool, shift: Time) -> Rich {
    let mut out = Rich::default();
    let mut open: Vec<(String, SpanStyle)> = Vec::new();
    let mut style = SpanStyle::default();
    let mut rest = src;
    while let Some(c) = rest.chars().next() {
        if let Some((tag, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>'))
            && tag.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/')
            && !tag.contains('<')
        {
            rest = after;
            if let Ok(t) = parse_ts(tag, 0) {
                out.marks.push((out.len, t - shift));
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim().to_ascii_lowercase();
                if let Some(i) = open.iter().rposition(|(n, _)| *n == name) {
                    open.remove(i);
                }
            } else {
                let end = tag.find([' ', '.', '\t']).unwrap_or(tag.len());
                let (name, attrs) = (tag[..end].to_ascii_lowercase(), &tag[end..]);
                let mut s = SpanStyle::default();
                match name.as_str() {
                    "b" | "strong" => s.bold = Some(true),
                    "i" | "em" => s.italic = Some(true),
                    "u" => s.underline = Some(true),
                    "s" | "strike" => s.strikethrough = Some(true),
                    "c" => s.color = attrs.split('.').find_map(named_color),
                    "font" => {
                        s.color = attrs.split_once("color=").and_then(|(_, v)| {
                            let v = v.trim_start();
                            let q = v.chars().next().filter(|q| matches!(q, '"' | '\''));
                            named_color(match q {
                                Some(q) => v[1..].split(q).next().unwrap_or_default(),
                                None => v.split_whitespace().next().unwrap_or_default(),
                            })
                        });
                    }
                    _ => {}
                }
                open.push((name, s));
            }
            style = open.iter().fold(SpanStyle::default(), |a, (_, s)| a.overlaid(s));
            continue;
        }
        if let Some((code, after)) = rest.strip_prefix("{\\").and_then(|r| r.split_once('}')) {
            // ASS codes are common in SRT files; only the position is kept.
            if let Some(n) = code.strip_prefix("an").and_then(|n| n.get(..1)).and_then(|n| n.parse().ok()) {
                out.align = Some(n);
            }
            rest = after;
            continue;
        }
        if entities && c == '&' {
            const NAMES: [(&str, char); 6] = [
                ("&amp;", '&'),
                ("&lt;", '<'),
                ("&gt;", '>'),
                ("&nbsp;", '\u{a0}'),
                ("&lrm;", '\u{200e}'),
                ("&rlm;", '\u{200f}'),
            ];
            if let Some((n, ch)) = NAMES.iter().find(|(n, _)| rest.starts_with(n)) {
                out.push(*ch, &style);
                rest = &rest[n.len()..];
                continue;
            }
        }
        out.push(c, &style);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn srt_text(s: &str) -> Rich {
    tagged(s, false, Time::ZERO)
}

fn vtt_text(s: &str) -> Rich {
    tagged(s, true, Time::ZERO)
}

/// `&HAABBGGRR&` or a plain number.
fn ass_color(s: &str) -> Option<Color> {
    let s = s.trim().trim_end_matches('&');
    let v = match s.strip_prefix("&H").or_else(|| s.strip_prefix("&h")) {
        Some(h) => u32::from_str_radix(h, 16).ok()?,
        None => s.parse::<i64>().ok()? as u32,
    };
    let part = |shift: u32| ((v >> shift) & 255) as f32 / 255.0;
    Some(Color { r: part(0), g: part(8), b: part(16), a: 1.0 })
}

#[derive(Clone, Default)]
struct AssStyle {
    look: SpanStyle,
    align: Option<u8>,
}

fn ass_text(src: &str, base: &AssStyle, start: Time) -> Rich {
    let mut out = Rich { align: base.align, ..Rich::default() };
    let mut style = base.look.clone();
    let (mut at, mut drawing) = (start, false);
    let mut rest = src;
    while let Some(c) = rest.chars().next() {
        if let Some((codes, after)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
            rest = after;
            for code in codes.split('\\').skip(1) {
                let code = code.trim();
                let on = |v: &str| v.parse::<i32>().is_ok_and(|n| n != 0);
                let num = |p: &str| code.strip_prefix(p).filter(|v| v.bytes().all(|b| b.is_ascii_digit()));
                if let Some(v) = num("b") {
                    style.bold = if v.is_empty() { base.look.bold } else { on(v).then_some(true) };
                } else if let Some(v) = num("i") {
                    style.italic = if v.is_empty() { base.look.italic } else { on(v).then_some(true) };
                } else if let Some(v) = num("u") {
                    style.underline = on(v).then_some(true);
                } else if let Some(v) = num("s") {
                    style.strikethrough = on(v).then_some(true);
                } else if let Some(v) = code.strip_prefix("1c").or_else(|| code.strip_prefix('c')) {
                    if v.is_empty() || v.starts_with('&') {
                        style.color = if v.is_empty() { base.look.color } else { ass_color(v) };
                    }
                } else if let Some(v) = num("an") {
                    out.align = v.parse().ok().filter(|n| (1..=9).contains(n)).or(out.align);
                } else if let Some(v) = num("kf").or_else(|| num("ko")).or_else(|| num("k")).or_else(|| num("K")) {
                    out.marks.push((out.len, at));
                    at += Time::from_millis(v.parse::<i64>().unwrap_or(0) * 10);
                } else if let Some(v) = num("p") {
                    drawing = on(v);
                } else if code.starts_with('r') {
                    style = base.look.clone();
                }
            }
            continue;
        }
        let (ch, len) = match rest.get(..2) {
            Some("\\N" | "\\n") => ('\n', 2),
            Some("\\h") => ('\u{a0}', 2),
            _ => (c, c.len_utf8()),
        };
        if !drawing {
            out.push(ch, &style);
        }
        rest = &rest[len..];
    }
    out
}

fn parse_ass(text: &str) -> Result<Vec<Cue>> {
    let fields = |l: &str| l.split(',').map(|f| f.trim().to_ascii_lowercase()).collect::<Vec<_>>();
    let mut styles: Vec<(String, AssStyle)> = Vec::new();
    let mut section = String::new();
    let mut format: Vec<String> = Vec::new();
    let mut cues = Vec::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.to_ascii_lowercase();
            format.clear();
            continue;
        }
        let Some((kind, value)) = line.split_once(':') else { continue };
        if kind.eq_ignore_ascii_case("format") {
            format = fields(value);
            continue;
        }
        let values: Vec<&str> = value.trim_start().splitn(format.len().max(1), ',').collect();
        let get = |name: &str| format.iter().position(|f| f == name).and_then(|k| values.get(k)).map(|v| v.trim());
        if section.contains("styles") && kind.eq_ignore_ascii_case("style") {
            let on = |name: &str| get(name).is_some_and(|v| v != "0").then_some(true);
            let white = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
            let look = SpanStyle {
                bold: on("bold"),
                italic: on("italic"),
                color: get("primarycolour").and_then(ass_color).filter(|c| *c != white),
                ..SpanStyle::default()
            };
            let align = get("alignment").and_then(|v| v.parse::<u8>().ok()).map(|n| match n {
                // SSA counts differently: 5–7 top, 9–11 middle.
                _ if section.contains("v4+") => n,
                5..=7 => n + 2,
                9..=11 => n - 5,
                _ => n,
            });
            // Bottom centre is where captions go anyway.
            let align = align.filter(|n| (1..=9).contains(n) && *n != 2);
            styles.push((get("name").unwrap_or_default().to_owned(), AssStyle { look, align }));
        } else if section.contains("events") && kind.eq_ignore_ascii_case("dialogue") {
            let start = parse_ts(get("start").unwrap_or_default(), i + 1)?;
            let end = parse_ts(get("end").unwrap_or_default(), i + 1)?;
            let name = get("style").unwrap_or_default().trim_start_matches('*');
            let base = styles.iter().find(|(n, _)| n == name).map_or_default(|(_, s)| s.clone());
            let cue = ass_text(values.last().copied().unwrap_or_default(), &base, start).cue(start, end);
            if end > start && !cue.text.is_empty() {
                cues.push(cue);
            }
        }
    }
    cues.sort_by_key(|c| c.start);
    Ok(cues)
}

/// Reads a caption file; `warnings` lists recoverable problems, e.g. an SRT cue
/// missing the blank line before the next one.
pub fn parse(text: &str, format: CaptionFormat) -> Result<Captions> {
    let mut warnings = Vec::new();
    let cues = match format {
        CaptionFormat::Srt => parse_blocks(text, false, &mut warnings)?,
        CaptionFormat::Vtt => parse_blocks(text, true, &mut warnings)?,
        CaptionFormat::Lrc => parse_lrc(text, Time::from_secs(3))?,
        CaptionFormat::Ass => parse_ass(text)?,
    };
    Ok(Captions { cues, warnings })
}

/// The text with `<b>`, `<i>` and `<u>` around styled parts.
fn marked_up(c: &Cue, vtt: bool) -> String {
    let mut out = String::with_capacity(c.text.len());
    let tags = |s: &SpanStyle| {
        [(s.bold, "b"), (s.italic, "i"), (s.underline, "u")]
            .into_iter()
            .filter(|(on, _)| *on == Some(true))
            .map(|(_, t)| t)
    };
    for (i, ch) in c.text.chars().enumerate() {
        let i = i as u32;
        for s in c.spans.iter().filter(|s| s.start == i) {
            tags(&s.style).for_each(|t| _ = write!(out, "<{t}>"));
        }
        match ch {
            '&' if vtt => out.push_str("&amp;"),
            '<' if vtt => out.push_str("&lt;"),
            '>' if vtt => out.push_str("&gt;"),
            _ => out.push(ch),
        }
        for s in c.spans.iter().filter(|s| s.end == i + 1) {
            tags(&s.style).collect::<Vec<_>>().into_iter().rev().for_each(|t| _ = write!(out, "</{t}>"));
        }
    }
    // A blank line would end the cue.
    out.split('\n').filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// The captions of a project, or of one track, in order.
pub fn cues_of(p: &crate::Project, track: Option<cl_core::TrackId>) -> Vec<Cue> {
    let mut cues: Vec<Cue> = p
        .timeline
        .tracks
        .iter()
        .filter(|t| track.is_none_or(|id| t.id == id))
        .flat_map(|t| &t.clips)
        .filter_map(|c| match &c.kind {
            crate::ClipKind::Caption(cap) if c.enabled => Some(Cue {
                start: c.start,
                end: c.end(),
                text: cap.text.clone(),
                spans: cap.spans.clone(),
                ..Cue::default()
            }),
            _ => None,
        })
        .collect();
    cues.sort_by_key(|c| c.start);
    cues
}

pub fn write(cues: &[Cue], format: CaptionFormat) -> String {
    let mut out = String::new();
    match format {
        CaptionFormat::Srt | CaptionFormat::Ass => {
            for (i, c) in cues.iter().enumerate() {
                let _ =
                    write!(out, "{}\n{} --> {}\n{}\n\n", i + 1, fmt_srt(c.start), fmt_srt(c.end), marked_up(c, false));
            }
        }
        CaptionFormat::Vtt => {
            out.push_str("WEBVTT\n\n");
            for c in cues {
                let _ = write!(out, "{} --> {}\n{}\n\n", fmt_vtt(c.start), fmt_vtt(c.end), marked_up(c, true));
            }
        }
        CaptionFormat::Lrc => {
            for c in cues {
                let ms = (c.start.as_secs_f64() * 1000.0).round() as i64;
                let line = c.text.replace('\n', " ");
                let _ = writeln!(out, "[{:02}:{:02}.{:02}]{line}", ms / 60_000, (ms / 1000) % 60, (ms % 1000) / 10);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::parse as parse_all;
    use super::*;

    fn parse(s: &str, f: CaptionFormat) -> Result<Vec<Cue>, CaptionError> {
        parse_all(s, f).map(|c| c.cues)
    }

    fn parse_with_warnings(s: &str, f: CaptionFormat) -> Result<(Vec<Cue>, Vec<CaptionWarning>), CaptionError> {
        parse_all(s, f).map(|c| (c.cues, c.warnings))
    }

    fn cue(a: i64, b: i64, text: &str) -> Cue {
        Cue { start: Time::from_millis(a), end: Time::from_millis(b), text: text.into(), ..Cue::default() }
    }

    const SRT: &str = "1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <i>world</i>\r\nline2\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nBye\r\n";

    #[test]
    fn srt_roundtrip() {
        let cues = parse(SRT, CaptionFormat::Srt).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Hello world\nline2");
        assert_eq!(cues[0].end, Time::from_millis(2500));
        let again = parse(&write(&cues, CaptionFormat::Srt), CaptionFormat::Srt).unwrap();
        assert_eq!(again, cues);
    }

    #[test]
    fn vtt_roundtrip_and_header() {
        let v = "WEBVTT\n\nNOTE comment\nmore\n\n00:01.000 --> 00:02.000 align:start\nHi\n";
        let cues = parse(v, CaptionFormat::Vtt).unwrap();
        assert_eq!(cues, vec![cue(1000, 2000, "Hi")]);
        assert!(parse("00:01.000 --> 00:02.000\nx", CaptionFormat::Vtt).is_err());
        assert_eq!(parse(&write(&cues, CaptionFormat::Vtt), CaptionFormat::Vtt).unwrap(), cues);
    }

    #[test]
    fn lrc() {
        let l = "[ti:Song]\n[00:01.00]One\n[00:03.50][00:10.00]Two\n";
        let cues = parse(l, CaptionFormat::Lrc).unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].end, Time::from_millis(3500));
        assert_eq!(cues[2].end, Time::from_secs(13));
        let w = write(&cues, CaptionFormat::Lrc);
        assert!(w.starts_with("[00:01.00]One"));
    }

    #[test]
    fn srt_missing_blank_separator_splits_and_warns() {
        let src =
            "1\r\n00:00:01,000 --> 00:00:02,500\r\nBonjour.\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nÀ bientôt.\r\n";
        let (cues, warnings) = parse_with_warnings(src, CaptionFormat::Srt).unwrap();
        assert_eq!(cues, vec![cue(1000, 2500, "Bonjour."), cue(3000, 4000, "À bientôt."),]);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].lines, vec![4, 5]);
        assert_eq!(parse(&write(&cues, CaptionFormat::Srt), CaptionFormat::Srt).unwrap(), cues);

        // Well-formed input (and numeric dialogue lines) produce no warnings.
        let (ok, w) = parse_with_warnings(SRT, CaptionFormat::Srt).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(w, Vec::<CaptionWarning>::new());
        let (n, w) = parse_with_warnings("1\n00:00:01,000 --> 00:00:02,000\n42\n", CaptionFormat::Srt).unwrap();
        assert_eq!(n[0].text, "42");
        assert_eq!(w, Vec::<CaptionWarning>::new());
    }

    #[test]
    fn missing_separator_without_index_and_in_vtt() {
        let src = "1\n00:00:01,000 --> 00:00:02,000\nA\n00:00:03,000 --> 00:00:04,000\nB\n";
        let (cues, w) = parse_with_warnings(src, CaptionFormat::Srt).unwrap();
        assert_eq!(cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(w[0].lines, vec![4]);
        let v = "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n00:03.000 --> 00:04.000\nYo\n";
        let (cues, w) = parse_with_warnings(v, CaptionFormat::Vtt).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(w[0].lines, vec![5]);
    }

    #[test]
    fn bad_timestamp_errors() {
        assert!(parse("1\n00:00:61,000 --> 00:00:62,000\nx\n", CaptionFormat::Srt).is_err());
    }

    fn look(s: &TextSpan) -> (u32, u32, SpanStyle) {
        (s.start, s.end, s.style.clone())
    }

    #[test]
    fn tags_become_spans() {
        let src =
            "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}a <b>bo<i>ld</i></b> 1 < 2 <font color=\"#ff0000\">red</font>\n";
        let c = &parse(src, CaptionFormat::Srt).unwrap()[0];
        assert_eq!((c.text.as_str(), c.align), ("a bold 1 < 2 red", Some(8)));
        let b = SpanStyle { bold: Some(true), ..Default::default() };
        let bi = SpanStyle { italic: Some(true), ..b.clone() };
        let red = SpanStyle { color: Some(Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }), ..Default::default() };
        assert_eq!(c.spans.iter().map(look).collect::<Vec<_>>(), [(2, 4, b), (4, 6, bi), (13, 16, red)]);
        let out = write(std::slice::from_ref(c), CaptionFormat::Srt);
        assert!(out.contains("a <b>bo</b><b><i>ld</i></b> 1 < 2 red"), "{out}");
    }

    #[test]
    fn spoken_words_keep_their_times() {
        let ms = Time::from_millis;
        let v = "WEBVTT\n\n00:01.000 --> 00:03.000\n<v Ann>one <00:01.500>two &amp;<00:02.000> three\n";
        let c = &parse(v, CaptionFormat::Vtt).unwrap()[0];
        assert_eq!(c.text, "one two & three");
        assert_eq!(c.word_times, [ms(0), ms(500), ms(750), ms(1000)]);
        let l = "[00:10.00]<00:10.00>one <00:10.40>two\n[00:12.00]plain\n";
        let c = parse(l, CaptionFormat::Lrc).unwrap();
        assert_eq!((c[0].text.as_str(), &c[0].word_times[..]), ("one two", &[ms(0), ms(400)][..]));
        assert_eq!(c[1].word_times, []);
    }

    #[test]
    fn ass_events_with_styles() {
        let a = "[Script Info]\nTitle: x\n\n[V4+ Styles]\n\
            Format: Name, Fontname, Fontsize, PrimaryColour, Bold, Italic, Alignment\n\
            Style: Default,Arial,20,&H00FFFFFF,0,0,2\nStyle: Top,Arial,20,&H0000FFFF,-1,0,8\n\n[Events]\n\
            Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
            Comment: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,no\n\
            Dialogue: 0,0:00:03.00,0:00:04.50,Default,,0,0,0,,{\\i1}Hi{\\i0}, you\\Nthere\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Top,,0,0,0,,{\\k50}la {\\k20}li\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Top,,0,0,0,,{\\p1}m 0 0 l 1 1{\\p0}\n";
        let c = parse(a, CaptionFormat::Ass).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].text.as_str(), c[0].align), ("la li", Some(8)));
        assert_eq!(c[0].word_times, [Time::ZERO, Time::from_millis(500)]);
        assert_eq!(c[0].spans[0].style.bold, Some(true));
        assert_eq!(c[0].spans[0].style.color, Some(Color { r: 1.0, g: 1.0, b: 0.0, a: 1.0 }));
        assert_eq!((c[1].text.as_str(), c[1].end), ("Hi, you\nthere", Time::from_millis(4500)));
        assert_eq!((c[1].spans[0].start, c[1].spans[0].end, c[1].spans[0].style.italic), (0, 2, Some(true)));
    }
}
