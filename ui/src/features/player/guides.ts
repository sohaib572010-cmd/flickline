// Smart guides: snapping of a moving box to the canvas and to other pictures.
import type { Bounds } from '../../core/scene';

/** A line to snap to, and the stretch of the object it belongs to. */
export interface Candidate {
  at: number;
  from: number;
  to: number;
}
export interface Candidates {
  x: Candidate[];
  y: Candidate[];
}
export interface GuideLine {
  axis: 'x' | 'y';
  at: number;
  from: number;
  to: number;
}
/** What holds on now: leaving it takes a longer way than reaching it. */
export interface Held {
  x: { at: number; edge: number } | null;
  y: { at: number; edge: number } | null;
}

export function candidates(
  others: readonly Bounds[],
  w: number,
  h: number,
  o: { thirds?: boolean; safe?: boolean } = {},
): Candidates {
  const parts = [0, 0.5, 1, ...(o.thirds ? [1 / 3, 2 / 3] : []), ...(o.safe ? [0.05, 0.1, 0.9, 0.95] : [])];
  return {
    x: [
      ...parts.map((p) => ({ at: p * w, from: 0, to: h })),
      ...others.flatMap((b) => [b.x0, (b.x0 + b.x1) / 2, b.x1].map((at) => ({ at, from: b.y0, to: b.y1 }))),
    ],
    y: [
      ...parts.map((p) => ({ at: p * h, from: 0, to: w })),
      ...others.flatMap((b) => [b.y0, (b.y0 + b.y1) / 2, b.y1].map((at) => ({ at, from: b.x0, to: b.x1 }))),
    ],
  };
}

function axis(
  edges: number[],
  list: readonly Candidate[],
  reach: number,
  leave: number,
  held: Held['x'],
): { d: number; held: Held['x'] } {
  if (held) {
    const d = held.at - (edges[held.edge] ?? NaN);
    if (Math.abs(d) <= leave) return { d, held };
  }
  let best: { d: number; held: Held['x'] } = { d: 0, held: null };
  let dist = reach;
  // The centre first: it wins when an edge is equally close.
  for (const edge of [1, 0, 2]) {
    const e = edges[edge];
    if (e === undefined) continue;
    for (const c of list) {
      const d = c.at - e;
      if (Math.abs(d) < dist - 1e-6) {
        dist = Math.abs(d);
        best = { d, held: { at: c.at, edge } };
      }
    }
  }
  return best;
}

/** Shift that snaps `box`, and the lines to draw. */
export function snapBox(
  box: Bounds,
  c: Candidates,
  reach: number,
  leave: number,
  held: Held,
): { dx: number; dy: number; lines: GuideLine[]; held: Held } {
  const x = axis([box.x0, (box.x0 + box.x1) / 2, box.x1], c.x, reach, leave, held.x);
  const y = axis([box.y0, (box.y0 + box.y1) / 2, box.y1], c.y, reach, leave, held.y);
  const b = { x0: box.x0 + x.d, x1: box.x1 + x.d, y0: box.y0 + y.d, y1: box.y1 + y.d };
  const lines: GuideLine[] = [];
  const draw = (ax: 'x' | 'y', edges: number[], list: readonly Candidate[], from: number, to: number): void => {
    const seen = new Map<number, GuideLine>();
    for (const e of edges)
      for (const k of list) {
        if (Math.abs(k.at - e) > 0.01) continue;
        const key = Math.round(k.at * 10);
        const l = seen.get(key) ?? { axis: ax, at: k.at, from, to };
        l.from = Math.min(l.from, k.from);
        l.to = Math.max(l.to, k.to);
        seen.set(key, l);
      }
    lines.push(...seen.values());
  };
  if (x.held) draw('x', [b.x0, (b.x0 + b.x1) / 2, b.x1], c.x, b.y0, b.y1);
  if (y.held) draw('y', [b.y0, (b.y0 + b.y1) / 2, b.y1], c.y, b.x0, b.x1);
  return { dx: x.d, dy: y.d, lines, held: { x: x.held, y: y.held } };
}
