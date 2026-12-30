//! Rich text: style spans over a text, and the words of a caption.
//!
//! Span offsets count Unicode scalar values of the *source* text (before case
//! mapping), end exclusive.

use cl_core::{Color, Time};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// What a span changes; `None` keeps the style of the whole text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct SpanStyle {
    pub color: Option<Color>,
    pub font_family: Option<String>,
    /// Factor on the text's font size.
    pub font_scale: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strikethrough: Option<bool>,
    /// Marker colour behind the words.
    pub background: Option<Color>,
}

impl SpanStyle {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Fields set in `top` win.
    pub fn overlaid(&self, top: &Self) -> Self {
        Self {
            color: top.color.or(self.color),
            font_family: top.font_family.clone().or_else(|| self.font_family.clone()),
            font_scale: top.font_scale.or(self.font_scale),
            bold: top.bold.or(self.bold),
            italic: top.italic.or(self.italic),
            underline: top.underline.or(self.underline),
            strikethrough: top.strikethrough.or(self.strikethrough),
            background: top.background.or(self.background),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TextSpan {
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub style: SpanStyle,
}

/// Sorts, clips to `len`, splits overlaps (later spans win field by field),
/// drops empty spans and joins equal neighbours.
pub fn normalize_spans(len: u32, spans: &mut Vec<TextSpan>) {
    for s in spans.iter_mut() {
        s.end = s.end.min(len);
        if let Some(k) = &mut s.style.font_scale {
            *k = if k.is_finite() { k.clamp(0.1, 10.0) } else { 1.0 };
        }
    }
    spans.retain(|s| s.start < s.end && !s.style.is_empty());
    let tidy =
        spans.windows(2).all(|w| w[0].end <= w[1].start && !(w[0].end == w[1].start && w[0].style == w[1].style));
    if tidy {
        return;
    }
    let mut cuts: Vec<u32> = spans.iter().flat_map(|s| [s.start, s.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<TextSpan> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let style = spans
            .iter()
            .filter(|s| s.start <= a && s.end >= b)
            .fold(SpanStyle::default(), |acc, s| acc.overlaid(&s.style));
        if style.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.end == a && l.style == style => l.end = b,
            _ => out.push(TextSpan { start: a, end: b, style }),
        }
    }
    *spans = out;
}

/// Follows an edit: `removed` scalars at `at` were replaced by `inserted` new
/// ones. New text inside or at the end of a span belongs to it.
pub fn shift_spans(spans: &mut Vec<TextSpan>, at: u32, removed: u32, inserted: u32) {
    let end = at + removed;
    for s in spans.iter_mut().filter(|s| s.end >= at) {
        if s.start < at {
            s.end = s.end.max(end) - removed + inserted;
        } else {
            s.start = s.start.max(end) - removed + inserted;
            s.end = s.end.max(end) - removed + inserted;
        }
    }
    spans.retain(|s| s.start < s.end);
}

/// The single edit that turns `old` into `new`: `(at, removed, inserted)`.
pub fn text_change(old: &str, new: &str) -> (u32, u32, u32) {
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max = a.len().min(b.len()) - pre;
    let suf = a.iter().rev().zip(b.iter().rev()).take(max).take_while(|(x, y)| x == y).count();
    (pre as u32, (a.len() - pre - suf) as u32, (b.len() - pre - suf) as u32)
}

/// Splits spans at a scalar offset into the spans of both halves.
pub fn split_spans(spans: &[TextSpan], at: u32) -> (Vec<TextSpan>, Vec<TextSpan>) {
    let left = spans.iter().filter(|s| s.start < at).map(|s| TextSpan { end: s.end.min(at), ..s.clone() }).collect();
    let right = spans
        .iter()
        .filter(|s| s.end > at)
        .map(|s| TextSpan { start: s.start.max(at) - at, end: s.end - at, style: s.style.clone() })
        .collect();
    (left, right)
}

/// Scalar ranges of the words of `text`.
pub fn words(text: &str) -> Vec<Range<u32>> {
    let mut v: Vec<Range<u32>> = Vec::new();
    let mut open: Option<u32> = None;
    let mut n = 0;
    for c in text.chars() {
        match (c.is_whitespace(), open) {
            (false, None) => open = Some(n),
            (true, Some(s)) => {
                v.push(s..n);
                open = None;
            }
            _ => {}
        }
        n += 1;
    }
    if let Some(s) = open {
        v.push(s..n);
    }
    v
}

/// How the word being spoken stands out in a caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum HighlightMode {
    /// Words stay coloured once spoken.
    Karaoke,
    /// The current word is coloured and larger.
    #[default]
    Pop,
    /// The current word sits on a coloured box.
    Box,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct WordHighlight {
    pub color: Color,
    pub background: Color,
    pub mode: HighlightMode,
}

impl Default for WordHighlight {
    fn default() -> Self {
        Self {
            color: Color::rgba(1.0, 0.85, 0.1, 1.0),
            background: Color::rgba(0.49, 0.23, 0.93, 1.0),
            mode: HighlightMode::Pop,
        }
    }
}

/// The highlighted part of a caption at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ActiveWord {
    pub start: u32,
    pub end: u32,
    pub style: WordHighlight,
}

/// Index of the word spoken at `t`. `times` are word starts relative to the
/// clip; without them the words share the duration by length.
pub fn word_at(text: &str, times: &[Time], t: Time, duration: Time) -> Option<(usize, Range<u32>)> {
    let ws = words(text);
    if ws.is_empty() {
        return None;
    }
    let i = if times.len() == ws.len() {
        times.iter().rposition(|x| *x <= t)?
    } else {
        // A word takes time for its letters plus a short gap.
        let cost = |w: &Range<u32>| f64::from(w.end - w.start) + 1.5;
        let total: f64 = ws.iter().map(cost).sum();
        let mut left = (t.as_secs_f64() / duration.as_secs_f64().max(1e-6)).clamp(0.0, 1.0) * total;
        ws.iter()
            .position(|w| {
                left -= cost(w);
                left < 0.0
            })
            .unwrap_or(ws.len() - 1)
    };
    ws.get(i).cloned().map(|w| (i, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn span(start: u32, end: u32, bold: bool) -> TextSpan {
        TextSpan { start, end, style: SpanStyle { bold: Some(bold), ..Default::default() } }
    }

    #[test]
    fn typing_extends_the_span_before_the_cursor() {
        let mut v = vec![span(0, 3, true), span(3, 6, false)];
        shift_spans(&mut v, 3, 0, 2);
        assert_eq!(v, vec![span(0, 5, true), span(5, 8, false)]);
        shift_spans(&mut v, 1, 6, 0);
        assert_eq!(v, vec![span(0, 1, true), span(1, 2, false)]);
        shift_spans(&mut v, 0, 2, 0);
        assert_eq!(v, vec![]);
    }

    #[test]
    fn words_follow_times_or_length() {
        let t = "one  two\nthree";
        assert_eq!(words(t), vec![0..3, 5..8, 9..14]);
        let s = Time::from_secs;
        assert_eq!(word_at(t, &[s(0), s(1), s(2)], s(1), s(4)).map(|w| w.0), Some(1));
        assert_eq!(word_at(t, &[], s(0), s(4)).map(|w| w.0), Some(0));
        assert_eq!(word_at(t, &[], s(4), s(4)).map(|w| w.0), Some(2));
        assert_eq!(word_at("  ", &[], s(1), s(4)), None);
    }

    #[test]
    fn change_between_texts() {
        assert_eq!(text_change("abcd", "abXcd"), (2, 0, 1));
        assert_eq!(text_change("aaa", "aa"), (2, 1, 0));
        assert_eq!(text_change("same", "same"), (4, 0, 0));
        assert_eq!(text_change("", "x"), (0, 0, 1));
    }

    /// One style per character: the obvious, slow model.
    fn paint(len: u32, spans: &[TextSpan]) -> Vec<SpanStyle> {
        (0..len)
            .map(|i| {
                spans
                    .iter()
                    .filter(|s| s.start <= i && i < s.end)
                    .fold(SpanStyle::default(), |a, s| a.overlaid(&s.style))
            })
            .collect()
    }

    fn arb_spans() -> impl Strategy<Value = Vec<TextSpan>> {
        prop::collection::vec((0u32..24, 0u32..24, any::<bool>(), prop::option::of(1u8..4)), 0..6).prop_map(|v| {
            v.into_iter()
                .map(|(a, b, bold, k)| TextSpan {
                    start: a,
                    end: b,
                    style: SpanStyle { bold: Some(bold), font_scale: k.map(f32::from), ..Default::default() },
                })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn normalizing_keeps_every_character_style(mut spans in arb_spans(), len in 0u32..24) {
            let want = paint(len, &spans);
            normalize_spans(len, &mut spans);
            prop_assert_eq!(paint(len, &spans), want);
            for w in spans.windows(2) {
                prop_assert!(w[0].end <= w[1].start);
                prop_assert!(!(w[0].end == w[1].start && w[0].style == w[1].style));
            }
            prop_assert!(spans.iter().all(|s| s.start < s.end && s.end <= len));
        }

        #[test]
        fn edits_match_the_per_character_model(mut spans in arb_spans(), at in 0u32..24, cut in 0u32..8, ins in 0u32..5) {
            let len = 24;
            normalize_spans(len, &mut spans);
            let cut = cut.min(len - at);
            let mut chars = paint(len, &spans);
            // New characters continue the one before them.
            let like = if at > 0 { chars[at as usize - 1].clone() } else { SpanStyle::default() };
            let tail = chars.split_off((at + cut) as usize);
            chars.truncate(at as usize);
            chars.extend((0..ins).map(|_| like.clone()));
            chars.extend(tail);
            shift_spans(&mut spans, at, cut, ins);
            prop_assert_eq!(paint(len - cut + ins, &spans), chars);
        }
    }
}
