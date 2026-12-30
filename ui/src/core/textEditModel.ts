// What a text editor holds: the text, its style spans and the selection.
// Pure functions, shared by the canvas editor and the inspector.
//
// The browser counts UTF-16 units, the project counts Unicode scalars.
import type { SpanStyle, TextSpan } from './ipc/model';

export interface TextState {
  text: string;
  spans: TextSpan[];
  /** UTF-16; `anchor` stays when the selection is extended, `head` moves. */
  anchor: number;
  head: number;
}

export const scalarLen = (s: string): number => {
  let n = 0;
  for (const _ of s) n++;
  return n;
};
/** UTF-16 offset → scalar offset. */
export const toScalar = (s: string, u16: number): number => scalarLen(s.slice(0, u16));
/** Scalar offset → UTF-16 offset. */
export function toUtf16(s: string, scalar: number): number {
  let at = 0;
  for (const c of s) {
    if (scalar-- <= 0) break;
    at += c.length;
  }
  return at;
}

const EMPTY: SpanStyle = {
  color: null,
  fontFamily: null,
  fontScale: null,
  bold: null,
  italic: null,
  underline: null,
  strikethrough: null,
  background: null,
};
const KEYS = Object.keys(EMPTY) as (keyof SpanStyle)[];

const sameStyle = (a: SpanStyle, b: SpanStyle): boolean =>
  KEYS.every((k) => a[k] === b[k] || JSON.stringify(a[k] ?? null) === JSON.stringify(b[k] ?? null));
const isEmpty = (a: SpanStyle): boolean => KEYS.every((k) => a[k] === null);
const overlay = (a: SpanStyle, top: Partial<SpanStyle>): SpanStyle => {
  const out = { ...a };
  for (const k of KEYS) if (top[k] !== null && top[k] !== undefined) Object.assign(out, { [k]: top[k] });
  return out;
};

/** Sorted, without overlaps (later wins), as `cl_model::spans::normalize_spans`. */
export function normalizeSpans(len: number, spans: readonly TextSpan[]): TextSpan[] {
  const v = spans.map((s) => ({ ...s, end: Math.min(s.end, len) })).filter((s) => s.start < s.end && !isEmpty(s.style));
  const cuts = [...new Set(v.flatMap((s) => [s.start, s.end]))].sort((a, b) => a - b);
  const out: TextSpan[] = [];
  for (let i = 0; i + 1 < cuts.length; i++) {
    const a = cuts[i] ?? 0;
    const b = cuts[i + 1] ?? 0;
    const style = v.filter((s) => s.start <= a && s.end >= b).reduce((acc, s) => overlay(acc, s.style), { ...EMPTY });
    if (isEmpty(style)) continue;
    const last = out[out.length - 1];
    if (last && last.end === a && sameStyle(last.style, style)) last.end = b;
    else out.push({ start: a, end: b, style });
  }
  return out;
}

/** Follows an edit; new text inside or at the end of a span belongs to it. */
export function shiftSpans(spans: readonly TextSpan[], at: number, removed: number, inserted: number): TextSpan[] {
  const end = at + removed;
  const move = (p: number): number => Math.max(p, end) - removed + inserted;
  return spans
    .map((s) =>
      s.end < at ? s : s.start < at ? { ...s, end: move(s.end) } : { ...s, start: move(s.start), end: move(s.end) },
    )
    .filter((s) => s.start < s.end);
}

/** The edit that turned `old` into `text`, in UTF-16. `caret` = where it ended. */
export function changeOf(old: string, text: string, caret?: number): { at: number; removed: number; inserted: number } {
  const max = Math.min(old.length, text.length);
  let suf = 0;
  const limit = caret === undefined ? max : Math.min(max, text.length - caret);
  if (caret !== undefined) while (suf < limit && old[old.length - 1 - suf] === text[text.length - 1 - suf]) suf++;
  let pre = 0;
  while (pre < max - suf && old[pre] === text[pre]) pre++;
  if (caret === undefined) while (suf < max - pre && old[old.length - 1 - suf] === text[text.length - 1 - suf]) suf++;
  return { at: pre, removed: old.length - pre - suf, inserted: text.length - pre - suf };
}

/** Applies what the text field now holds. */
export function input(s: TextState, text: string, anchor: number, head: number): TextState {
  if (text === s.text) return { ...s, anchor, head };
  const ch = changeOf(s.text, text, Math.max(anchor, head));
  const at = toScalar(s.text, ch.at);
  const removed = scalarLen(s.text.slice(ch.at, ch.at + ch.removed));
  const inserted = scalarLen(text.slice(ch.at, ch.at + ch.inserted));
  const spans = s.spans.length ? shiftSpans(s.spans, at, removed, inserted) : s.spans;
  return { text, spans, anchor, head };
}

export const range = (s: TextState): [number, number] => [Math.min(s.anchor, s.head), Math.max(s.anchor, s.head)];
export const hasRange = (s: TextState): boolean => s.anchor !== s.head;

/** Styles the UTF-16 range `a..b`; `null` fields fall back to the text's own style. */
export function styleRange(s: TextState, a: number, b: number, style: Partial<SpanStyle>): TextSpan[] {
  const len = scalarLen(s.text);
  const from = toScalar(s.text, a);
  const to = toScalar(s.text, b);
  if (from >= to) return s.spans;
  const cleared = KEYS.filter((k) => k in style && style[k] === null);
  let spans = s.spans;
  if (cleared.length)
    spans = spans.flatMap((sp) => {
      if (sp.end <= from || sp.start >= to) return [sp];
      const mid = { ...sp.style };
      for (const k of cleared) mid[k] = null;
      return [
        { ...sp, end: Math.min(sp.end, from) },
        { start: Math.max(sp.start, from), end: Math.min(sp.end, to), style: mid },
        { ...sp, start: Math.max(sp.start, to) },
      ].filter((x) => x.start < x.end);
    });
  return normalizeSpans(len, [...spans, { start: from, end: to, style: { ...EMPTY, ...style } }]);
}

/** Removes `fields` from every span: the whole text has just been set to one value. */
export function clearSpanFields(len: number, spans: readonly TextSpan[], fields: (keyof SpanStyle)[]): TextSpan[] {
  if (!spans.some((s) => fields.some((f) => s.style[f] !== null))) return [...spans];
  return normalizeSpans(
    len,
    spans.map((s) => {
      const style = { ...s.style };
      for (const f of fields) style[f] = null;
      return { ...s, style };
    }),
  );
}

/** The value shared by the whole range `a..b`, or `undefined` when it varies. */
export function rangeValue<K extends keyof SpanStyle>(
  s: TextState,
  a: number,
  b: number,
  key: K,
  base: NonNullable<SpanStyle[K]>,
): NonNullable<SpanStyle[K]> | undefined {
  const from = toScalar(s.text, a);
  const to = Math.max(from + 1, toScalar(s.text, b));
  const seen = new Map<string, NonNullable<SpanStyle[K]>>();
  let at = from;
  const add = (v: NonNullable<SpanStyle[K]>): void => void seen.set(JSON.stringify(v), v);
  for (const sp of s.spans) {
    if (sp.end <= from || sp.start >= to) continue;
    if (sp.start > at) add(base);
    add(sp.style[key] ?? base);
    at = sp.end;
  }
  if (at < to) add(base);
  return seen.size === 1 ? [...seen.values()][0] : undefined;
}

// ---------------------------------------------------------------- words, lines

interface Segment {
  index: number;
  segment: string;
  isWordLike?: boolean;
}
type SegmenterCtor = new (
  l?: string,
  o?: { granularity: 'word' | 'grapheme' },
) => {
  segment: (s: string) => Iterable<Segment>;
};
const Segmenter = (Intl as unknown as { Segmenter?: SegmenterCtor }).Segmenter;
const wordSeg = Segmenter ? new Segmenter(undefined, { granularity: 'word' }) : null;

function segments(text: string): Segment[] {
  if (wordSeg) return [...wordSeg.segment(text)];
  return [...text.matchAll(/[\p{L}\p{N}\p{M}_]+|\s+|[^\p{L}\p{N}\p{M}_\s]/gu)].map((m) => ({
    index: m.index,
    segment: m[0],
  }));
}

const graphemes = Segmenter ? new Segmenter(undefined, { granularity: 'grapheme' }) : null;

/** The offset one character (or word) further in the text. */
export function stepFrom(text: string, offset: number, dir: 1 | -1, word: boolean): number {
  const ends = word
    ? // Stops at word starts going back and at word ends going forward.
      segments(text)
        .filter((s) => /[\p{L}\p{N}]/u.test(s.segment))
        .map((s) => (dir < 0 ? s.index : s.index + s.segment.length))
    : graphemes
      ? Array.from(graphemes.segment(text), (s) => s.index)
      : Array.from(text.matchAll(/\P{M}\p{M}*/gsu), (m) => m.index);
  return dir < 0 ? (ends.filter((x) => x < offset).pop() ?? 0) : (ends.find((x) => x > offset) ?? text.length);
}

/** The word (or run of blanks) at an offset. */
export function wordAt(text: string, offset: number): [number, number] {
  const line = lineAt(text, offset);
  const part = text.slice(line[0], line[1]);
  const at = offset - line[0];
  let hit: [number, number] = line;
  for (const s of segments(part)) {
    if (s.index > at) break;
    hit = [line[0] + s.index, line[0] + s.index + s.segment.length];
  }
  return hit;
}

/** The paragraph at an offset, without its line break. */
export function lineAt(text: string, offset: number): [number, number] {
  const a = offset > 0 ? text.lastIndexOf('\n', offset - 1) + 1 : 0;
  const b = text.indexOf('\n', offset);
  return [a, b < 0 ? text.length : b];
}
