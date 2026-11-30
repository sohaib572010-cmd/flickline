//! Caption import/export: SRT, WebVTT and LRC (§17.7), with legacy
//! encoding detection.

use crate::{IoError, Result};
use cl_core::Time;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start: Time,
    pub end: Time,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum CaptionFormat {
    Srt,
    Vtt,
    Lrc,
}

impl CaptionFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "lrc" => Some(Self::Lrc),
            _ => None,
        }
    }
}

/// Decodes bytes to text: UTF-8 (with/without BOM), UTF-16 BOM, else detected legacy encoding.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return encoding_rs::UTF_16LE.decode(bytes).0.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return encoding_rs::UTF_16BE.decode(bytes).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(bytes, true);
    det.guess(None, chardetng::Utf8Detection::Allow).decode(bytes).0.into_owned()
}

fn parse_ts(s: &str, line: usize) -> Result<Time> {
    let err = || IoError::Caption { line, msg: format!("bad timestamp `{s}`") };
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

fn parse_blocks(text: &str, vtt: bool) -> Result<Vec<Cue>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    if vtt {
        match lines.peek() {
            Some((_, l)) if l.trim_start_matches('\u{feff}').starts_with("WEBVTT") => {
                lines.next();
            }
            _ => return Err(IoError::Caption { line: 1, msg: "missing WEBVTT header".into() }),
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
        let mut body = Vec::new();
        while let Some((_, l)) = lines.peek() {
            if l.trim().is_empty() {
                break;
            }
            body.push(strip_tags(l));
            lines.next();
        }
        if end > start {
            cues.push(Cue { start, end, text: body.join("\n") });
        }
    }
    cues.sort_by_key(|c| c.start);
    Ok(cues)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0;
    for ch in s.chars() {
        match ch {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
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
            cues.push(Cue { start: (*t).max(Time::ZERO), end, text: txt.clone() });
        }
    }
    Ok(cues)
}

pub fn parse(text: &str, format: CaptionFormat) -> Result<Vec<Cue>> {
    match format {
        CaptionFormat::Srt => parse_blocks(text, false),
        CaptionFormat::Vtt => parse_blocks(text, true),
        CaptionFormat::Lrc => parse_lrc(text, Time::from_secs(3)),
    }
}

pub fn write(cues: &[Cue], format: CaptionFormat) -> String {
    let mut out = String::new();
    match format {
        CaptionFormat::Srt => {
            for (i, c) in cues.iter().enumerate() {
                let _ = write!(out, "{}\n{} --> {}\n{}\n\n", i + 1, fmt_srt(c.start), fmt_srt(c.end), c.text);
            }
        }
        CaptionFormat::Vtt => {
            out.push_str("WEBVTT\n\n");
            for c in cues {
                let _ = write!(out, "{} --> {}\n{}\n\n", fmt_vtt(c.start), fmt_vtt(c.end), c.text);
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
    use super::*;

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
        assert_eq!(cues, vec![Cue { start: Time::from_secs(1), end: Time::from_secs(2), text: "Hi".into() }]);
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
    fn decodes_legacy_and_bom() {
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
        let latin1 = encoding_rs::WINDOWS_1252.encode("café crème").0;
        assert_eq!(decode_text(&latin1), "café crème");
    }

    #[test]
    fn bad_timestamp_errors() {
        assert!(parse("1\n00:00:61,000 --> 00:00:62,000\nx\n", CaptionFormat::Srt).is_err());
    }
}
