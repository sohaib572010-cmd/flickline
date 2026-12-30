// Text layout for the browser mock: Canvas2D widths and a simple word wrap.
// The app uses `cl_render::text::layout`; both return the same shape.
import type { TextSource, TextStyle } from './model';
import type { ClusterBox, LineBox, TextLayout } from '../textLayout';

let ctx: CanvasRenderingContext2D | null | undefined;

export const mockFont = (st: TextStyle, px: number, bold = st.bold, italic = st.italic): string =>
  `${italic ? 'italic ' : ''}${bold ? '700 ' : ''}${px}px ${st.fontFamily === 'Sans' ? 'sans-serif' : JSON.stringify(st.fontFamily)}`;

const RTL = /[\u0590-\u08FF\uFB1D-\uFDFF\uFE70-\uFEFC]/;
const STRONG = /[\p{L}]/u;

export function mockCase(s: string, c: TextStyle['case']): string {
  // Only mappings that keep the length, so offsets stay the source's.
  const map = (t: string, f: (x: string) => string): string =>
    Array.from(t)
      .map((ch) => (f(ch).length === ch.length ? f(ch) : ch))
      .join('');
  if (c === 'upper') return map(s, (x) => x.toUpperCase());
  if (c === 'lower') return map(s, (x) => x.toLowerCase());
  if (c === 'title') return s.replace(/(^|\s)(\S)/g, (_, a: string, b: string) => a + map(b, (x) => x.toUpperCase()));
  return s;
}

export function mockLayout(src: TextSource, canvasW: number, canvasH: number): TextLayout {
  const st = src.style;
  const k = Math.min(canvasW, canvasH) / 1080;
  const px = Math.max(1, st.fontSize) * k;
  ctx ??= typeof document === 'undefined' ? null : document.createElement('canvas').getContext('2d');
  const c = ctx;
  if (c) c.font = mockFont(st, px);
  const gap = (st.letterSpacing / 100) * px;
  const width = (s: string): number =>
    (c?.measureText(s).width || Array.from(s).length * px * 0.55) + gap * Math.max(0, s.length);
  const text = mockCase(src.content, st.case);
  const lh = px * Math.max(0.5, st.lineSpacing);
  const wrap = st.wrapWidth === null ? Infinity : st.wrapWidth * canvasW;
  const rows: { start: number; end: number; hard: boolean }[] = [];
  let at = 0;
  for (const para of text.split('\n')) {
    let from = 0;
    while (wrap < Infinity && width(para.slice(from)) > wrap) {
      let n = from;
      let cut = from;
      for (const ch of para.slice(from)) {
        if (n > from && width(para.slice(from, n + ch.length)) > wrap) break;
        n += ch.length;
        if (/\s/.test(ch)) cut = n;
      }
      const next = cut > from ? cut : n;
      rows.push({ start: at + from, end: at + next, hard: false });
      from = next;
    }
    rows.push({ start: at + from, end: at + para.length, hard: true });
    at += para.length + 1;
  }
  const lastRow = rows[rows.length - 1];
  if (lastRow) lastRow.hard = false;
  const widths = rows.map((r) => width(text.slice(r.start, r.end).replace(/\s$/, r.hard ? ' ' : '')));
  const w = Math.max(px * 0.3, ...widths);
  const h = rows.length * lh;
  const lines = rows.map((r, i): LineBox => {
    const lw = widths[i] ?? 0;
    const s = text.slice(r.start, r.end);
    const strong = STRONG.exec(s)?.[0];
    const rtl = st.direction === 'auto' ? !!strong && RTL.test(strong) : st.direction === 'rtl';
    const x = st.align === 'left' ? -w / 2 : st.align === 'right' ? w / 2 - lw : -lw / 2;
    const clusters: ClusterBox[] = [];
    let n = 0;
    for (const ch of s) {
      const a = Math.min(lw, width(s.slice(0, n)));
      const b = Math.min(lw, width(s.slice(0, n + ch.length)));
      clusters.push({
        start: r.start + n,
        end: r.start + n + ch.length,
        x: rtl ? x + lw - b : x + a,
        w: b - a,
        rtl,
      });
      n += ch.length;
    }
    if (rtl) clusters.reverse();
    const y = -h / 2 + i * lh;
    return { ...r, x, y, w: lw, h: lh, baseline: y + lh * 0.75, rtl, hardBreak: r.hard, clusters };
  });
  return { width: w, height: h, inkMargin: 8 * k, lines, warp: { type: 'none' }, missingGlyphs: false };
}
