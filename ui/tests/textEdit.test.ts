import { describe, expect, it } from 'vitest';
import type { SpanStyle, TextSpan } from '../src/core/ipc/model';
import {
  changeOf,
  clearSpanFields,
  input,
  lineAt,
  normalizeSpans,
  rangeValue,
  shiftSpans,
  stepFrom,
  styleRange,
  toScalar,
  toUtf16,
  wordAt,
} from '../src/core/textEditModel';
import {
  caretAt,
  hitText,
  lineEnd,
  lineStart,
  moveLine,
  selectionRects,
  unwarpPoint,
  warpPoint,
  type TextLayout,
  type Warp,
} from '../src/core/textLayout';

const none: SpanStyle = {
  color: null,
  fontFamily: null,
  fontScale: null,
  bold: null,
  italic: null,
  underline: null,
  strikethrough: null,
  background: null,
};
const span = (start: number, end: number, s: Partial<SpanStyle>): TextSpan => ({
  start,
  end,
  style: { ...none, ...s },
});
const state = (text: string, spans: TextSpan[] = []) => ({ text, spans, anchor: 0, head: 0 });

describe('text offsets', () => {
  it('converts between UTF-16 and scalars', () => {
    const s = 'a😀b';
    expect(toScalar(s, 3)).toBe(2);
    expect(toUtf16(s, 2)).toBe(3);
    expect(toUtf16(s, 9)).toBe(4);
  });
  it('finds paragraphs, also with a leading line break', () => {
    expect(lineAt('\nab\n', 0)).toEqual([0, 0]);
    expect(lineAt('\nab\n', 2)).toEqual([1, 3]);
    expect(lineAt('\nab\n', 4)).toEqual([4, 4]);
  });
  it('finds words in both scripts', () => {
    expect(wordAt('one two', 5)).toEqual([4, 7]);
    expect(wordAt('مرحبا بكم', 2)).toEqual([0, 5]);
  });
});

describe('caret steps', () => {
  it('moves over whole characters and words', () => {
    const s = 'a👨‍👩‍👧é b, two';
    expect(stepFrom(s, 1, 1, false)).toBe(9);
    expect(stepFrom(s, 9, -1, false)).toBe(1);
    expect(stepFrom('one, two', 0, 1, true)).toBe(3);
    expect(stepFrom('one, two', 3, 1, true)).toBe(8);
    expect(stepFrom('one, two', 8, -1, true)).toBe(5);
    expect(stepFrom('one', 0, -1, false)).toBe(0);
  });
});

describe('edits', () => {
  it('uses the caret to place a repeated letter', () => {
    expect(changeOf('aaa', 'aaaa', 1)).toEqual({ at: 0, removed: 0, inserted: 1 });
    expect(changeOf('aaa', 'aaaa', 4)).toEqual({ at: 3, removed: 0, inserted: 1 });
    expect(changeOf('hello', 'heo')).toEqual({ at: 2, removed: 2, inserted: 0 });
  });
  it('random edits always rebuild the new text', () => {
    let seed = 7;
    const rnd = (n: number): number => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
    let text = 'aab';
    for (let i = 0; i < 500; i++) {
      const a = rnd(text.length + 1);
      const del = rnd(Math.min(4, text.length - a + 1));
      const ins = 'abab'.slice(0, rnd(4));
      const next = text.slice(0, a) + ins + text.slice(a + del);
      const c = changeOf(text, next, a + ins.length);
      expect(text.slice(0, c.at) + next.slice(c.at, c.at + c.inserted) + text.slice(c.at + c.removed)).toBe(next);
      text = next.slice(0, 30);
    }
  });
  it('typing at the end of a span extends it, before it shifts it', () => {
    const spans = [span(2, 4, { bold: true })];
    expect(shiftSpans(spans, 4, 0, 1)).toEqual([span(2, 5, { bold: true })]);
    expect(shiftSpans(spans, 0, 0, 3)).toEqual([span(5, 7, { bold: true })]);
    expect(shiftSpans(spans, 1, 4, 0)).toEqual([]);
  });
  it('spans count emoji as one character', () => {
    const s = input(state('😀ab', [span(1, 2, { bold: true })]), '😀😀ab', 4, 4);
    expect(s.spans).toEqual([span(2, 3, { bold: true })]);
  });
});

describe('letter styles', () => {
  it('later spans win and equal neighbours join', () => {
    expect(normalizeSpans(9, [span(0, 4, { bold: true }), span(4, 6, { bold: true })])).toEqual([
      span(0, 6, { bold: true }),
    ]);
    expect(normalizeSpans(3, [span(0, 9, { bold: true }), span(1, 2, { bold: false })])).toEqual([
      span(0, 1, { bold: true }),
      span(1, 2, { bold: false }),
      span(2, 3, { bold: true }),
    ]);
  });
  it('styles and clears a range without touching the rest', () => {
    const s = state('abcdef', [span(0, 6, { bold: true, italic: true })]);
    expect(styleRange(s, 2, 4, { bold: null })).toEqual([
      span(0, 2, { bold: true, italic: true }),
      span(2, 4, { italic: true }),
      span(4, 6, { bold: true, italic: true }),
    ]);
    expect(clearSpanFields(6, s.spans, ['bold'])).toEqual([span(0, 6, { italic: true })]);
  });
  it('reports mixed values', () => {
    const s = state('abcd', [span(0, 2, { bold: true })]);
    expect(rangeValue(s, 0, 2, 'bold', false)).toBe(true);
    expect(rangeValue(s, 0, 4, 'bold', false)).toBeUndefined();
    expect(rangeValue(s, 2, 4, 'bold', false)).toBe(false);
  });
});

// "ab " wraps to "cd", then a line break and an Arabic line; 10 px per letter.
const layout: TextLayout = {
  width: 30,
  height: 60,
  inkMargin: 0,
  warp: { type: 'none' },
  missingGlyphs: false,
  lines: [
    {
      start: 0,
      end: 3,
      x: -10,
      y: -30,
      w: 20,
      h: 20,
      baseline: -14,
      rtl: false,
      hardBreak: false,
      clusters: [
        { start: 0, end: 1, x: -10, w: 10, rtl: false },
        { start: 1, end: 2, x: 0, w: 10, rtl: false },
        { start: 2, end: 3, x: 10, w: 0, rtl: false },
      ],
    },
    {
      start: 3,
      end: 5,
      x: -10,
      y: -10,
      w: 20,
      h: 20,
      baseline: 6,
      rtl: false,
      hardBreak: true,
      clusters: [
        { start: 3, end: 4, x: -10, w: 10, rtl: false },
        { start: 4, end: 5, x: 0, w: 10, rtl: false },
      ],
    },
    {
      start: 6,
      end: 8,
      x: -10,
      y: 10,
      w: 20,
      h: 20,
      baseline: 26,
      rtl: true,
      hardBreak: false,
      clusters: [
        { start: 7, end: 8, x: -10, w: 10, rtl: true },
        { start: 6, end: 7, x: 0, w: 10, rtl: true },
      ],
    },
  ],
};

describe('caret', () => {
  it('every offset has a place and finds it again', () => {
    for (const o of [0, 1, 3, 4, 5, 6, 7, 8]) {
      const c = caretAt(layout, { offset: o });
      const hit = hitText(layout, c.x, c.y + 5);
      expect(hit.offset).toBe(o);
    }
  });
  it('right-to-left lines start on the right', () => {
    expect(caretAt(layout, { offset: 6 }).x).toBe(10);
    expect(caretAt(layout, { offset: 8 }).x).toBe(-10);
  });
  it('a click behind a wrapped line stays on it', () => {
    expect(caretAt(layout, hitText(layout, 500, -20)).line).toBe(0);
  });
  it('Home, End, Up and Down', () => {
    expect(lineStart(layout, { offset: 4 })).toEqual({ offset: 3 });
    expect(lineEnd(layout, { offset: 4 })).toEqual({ offset: 5 });
    expect(lineEnd(layout, { offset: 0 })).toEqual({ offset: 2 });
    expect(moveLine(layout, { offset: 5 }, -1, 0).offset).toBe(1);
    expect(moveLine(layout, { offset: 0 }, -1, 0).offset).toBe(0);
    expect(moveLine(layout, { offset: 7 }, 1, 0).offset).toBe(8);
  });
  it('selection covers letters and line breaks', () => {
    const r = selectionRects(layout, 1, 6);
    expect(r[0]).toMatchObject({ x: 0, w: 10 });
    expect(r[1]).toMatchObject({ x: -10, w: 20 });
    expect(r).toHaveLength(3);
  });
  it('bending can be undone', () => {
    const warps: Warp[] = [
      { type: 'quarter' },
      { type: 'arc', radius: 200, dx: 3, dy: -9 },
      { type: 'arc', radius: -150, dx: 0, dy: 20 },
    ];
    for (const w of warps)
      for (const [x, y] of [
        [0, 0],
        [60, -20],
        [-90, 30],
      ] as const) {
        const p = warpPoint(w, x, y);
        const q = unwarpPoint(w, p.x, p.y);
        expect(q.x).toBeCloseTo(x, 4);
        expect(q.y).toBeCloseTo(y, 4);
      }
  });
});
