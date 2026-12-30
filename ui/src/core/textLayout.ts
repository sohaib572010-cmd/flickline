// Text geometry as the engine computes it (`cl_render::text::layout`), and the
// caret maths on top of it. Offsets are UTF-16 indices into the source text.
import type { Vec2 } from './ipc/model';

export interface ClusterBox {
  start: number;
  end: number;
  x: number;
  w: number;
  rtl: boolean;
}

export interface LineBox {
  /** Without the line break. */
  start: number;
  end: number;
  x: number;
  y: number;
  w: number;
  h: number;
  baseline: number;
  rtl: boolean;
  /** The line ends with a line break in the text. */
  hardBreak: boolean;
  /** Left to right as drawn. */
  clusters: ClusterBox[];
}

/** How the straight lines are bent into the drawn picture. */
export type Warp = { type: 'none' } | { type: 'quarter' } | { type: 'arc'; radius: number; dx: number; dy: number };

/** Canvas pixels at scale 1; the origin is the centre of the content box, y down. */
export interface TextLayout {
  width: number;
  height: number;
  inkMargin: number;
  lines: LineBox[];
  warp: Warp;
  missingGlyphs: boolean;
}

/** A place between two characters. `up`: at a soft wrap, the end of the line before. */
export interface CaretPos {
  offset: number;
  up?: boolean;
}

export interface CaretLine {
  line: number;
  x: number;
  y: number;
  h: number;
}

export interface SelRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const clamp = (v: number, a: number, b: number): number => Math.max(a, Math.min(b, v));

export function warpPoint(w: Warp, x: number, y: number): Vec2 {
  if (w.type === 'quarter') return { x: -y, y: x };
  if (w.type === 'arc') {
    const a = x / w.radius;
    const r = w.radius - y;
    return { x: r * Math.sin(a) + w.dx, y: w.radius - r * Math.cos(a) + w.dy };
  }
  return { x, y };
}

export function unwarpPoint(w: Warp, x: number, y: number): Vec2 {
  if (w.type === 'quarter') return { x: y, y: -x };
  if (w.type === 'arc') {
    const px = x - w.dx;
    const py = w.radius - (y - w.dy);
    const sg = Math.sign(w.radius) || 1;
    return { x: Math.atan2(px * sg, py * sg) * w.radius, y: w.radius - Math.hypot(px, py) * sg };
  }
  return { x, y };
}

/** Index of the line that holds a caret. */
export function lineOf(l: TextLayout, pos: CaretPos): number {
  const { lines } = l;
  for (let i = 0; i < lines.length; i++) {
    const a = lines[i];
    const b = lines[i + 1];
    if (!a) break;
    if (pos.offset < a.end) return i;
    if (pos.offset === a.end && (a.hardBreak || !b || pos.up || b.start > pos.offset)) return i;
    if (b && pos.offset < b.start) return i;
  }
  return Math.max(0, lines.length - 1);
}

/** Where the caret is drawn: beside the character typed last. */
export function caretAt(l: TextLayout, pos: CaretPos): CaretLine {
  const i = lineOf(l, pos);
  const line = l.lines[i];
  if (!line) return { line: 0, x: 0, y: -l.height / 2, h: l.height };
  const at = (x: number): CaretLine => ({ line: i, x, y: line.y, h: line.h });
  const { offset } = pos;
  const before = line.clusters.find((c) => c.end === offset);
  if (before) return at(before.rtl ? before.x : before.x + before.w);
  const after = line.clusters.find((c) => c.start === offset);
  if (after) return at(after.rtl ? after.x + after.w : after.x);
  // Inside a cluster (a surrogate pair, an emoji sequence).
  const inside = line.clusters.find((c) => c.start < offset && offset < c.end);
  if (inside) return at(inside.rtl ? inside.x + inside.w : inside.x);
  const start = offset <= line.start;
  return at(start === line.rtl ? line.x + line.w : line.x);
}

/** The caret for a point, in straight coordinates. */
export function hitText(l: TextLayout, x: number, y: number): CaretPos {
  const { lines } = l;
  if (!lines.length) return { offset: 0 };
  // The nearest row; stacked columns share rows, so the column decides next.
  const out = (v: number, a: number, len: number): number => Math.max(a - v, v - a - len, 0);
  let best = 0;
  let dist = Infinity;
  lines.forEach((r, i) => {
    const d = out(y, r.y, r.h) * 1000 + out(x, r.x, r.w);
    if (d < dist) {
      best = i;
      dist = d;
    }
  });
  return hitLine(l, best, x);
}

export function hitLine(l: TextLayout, i: number, x: number): CaretPos {
  const line = l.lines[i];
  if (!line) return { offset: 0 };
  const cs = line.clusters;
  const first = cs[0];
  const last = cs[cs.length - 1];
  if (!first || !last) return { offset: line.start };
  const c = cs.find((q) => x < q.x + q.w && q.w > 0) ?? (x < first.x ? first : last);
  const right = x >= c.x + c.w / 2;
  let offset = right === c.rtl ? c.start : c.end;
  // The blank at a wrap has no width: the caret stays in front of it.
  const wraps = !line.hardBreak && i < l.lines.length - 1;
  const blank = wraps ? cs.find((q) => q.w === 0 && q.end === line.end) : undefined;
  if (blank && offset >= blank.start) offset = blank.start;
  return wraps && offset === line.end ? { offset, up: true } : { offset };
}

export const lineStart = (l: TextLayout, pos: CaretPos): CaretPos => ({
  offset: l.lines[lineOf(l, pos)]?.start ?? 0,
});

export function lineEnd(l: TextLayout, pos: CaretPos): CaretPos {
  const i = lineOf(l, pos);
  const line = l.lines[i];
  if (!line) return { offset: 0 };
  if (line.hardBreak || i === l.lines.length - 1) return { offset: line.end };
  const blank = line.clusters.find((q) => q.w === 0 && q.end === line.end);
  return blank ? { offset: blank.start } : { offset: line.end, up: true };
}

/** Caret one line up or down, keeping the column `x`. */
export function moveLine(l: TextLayout, pos: CaretPos, dir: 1 | -1, x: number): CaretPos {
  const i = lineOf(l, pos) + dir;
  if (i < 0) return { offset: 0 };
  if (i >= l.lines.length) return { offset: l.lines[l.lines.length - 1]?.end ?? pos.offset };
  return hitLine(l, i, x);
}

/** Boxes of the selection `a..b`, joined per run of neighbours. */
export function selectionRects(l: TextLayout, a: number, b: number): SelRect[] {
  const out: SelRect[] = [];
  if (a >= b) return out;
  for (const line of l.lines) {
    if (line.end < a || line.start >= b) continue;
    let run: SelRect | null = null;
    for (const c of line.clusters) {
      if (c.start < b && c.end > a) {
        if (run && Math.abs(run.x + run.w - c.x) < 0.5) run.w = c.x + c.w - run.x;
        else out.push((run = { x: c.x, y: line.y, w: c.w, h: line.h }));
      } else run = null;
    }
    // A selected line break shows as a small tail.
    if (line.hardBreak && a <= line.end && b > line.end) {
      const w = line.h * 0.2;
      out.push({ x: line.rtl ? line.x - w : line.x + line.w, y: line.y, w, h: line.h });
    }
  }
  return out.filter((r) => r.w > 0.01);
}

/** Outline of a straight rectangle after bending. */
export function warpRect(w: Warp, r: SelRect): Vec2[] {
  const n = w.type === 'arc' ? clamp(Math.ceil(Math.abs(r.w / w.radius) * 12), 1, 48) : 1;
  const top: Vec2[] = [];
  const bottom: Vec2[] = [];
  for (let i = 0; i <= n; i++) {
    const x = r.x + (r.w * i) / n;
    top.push(warpPoint(w, x, r.y));
    bottom.push(warpPoint(w, x, r.y + r.h));
  }
  return [...top, ...bottom.reverse()];
}
