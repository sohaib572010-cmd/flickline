// Snapping engine (PLAN §15): nearest candidate time within a pixel threshold.
import { FLICKS_PER_SECOND } from '../../core/time';
import { lowerBound } from '../../core/util';

export interface SnapResult {
  time: number;
  snapped: boolean;
  guide: number | null;
}

/** Snaps any of `edges` (times that move together) to the nearest candidate. */
export function snapEdges(
  edges: number[],
  candidates: number[],
  pxPerSec: number,
  thresholdPx: number,
): { delta: number; guide: number | null } {
  const tol = (thresholdPx / pxPerSec) * FLICKS_PER_SECOND;
  let best: { d: number; guide: number } | null = null;
  for (const e of edges) {
    for (const c of candidates) {
      const d = c - e;
      if (Math.abs(d) <= tol && (!best || Math.abs(d) < Math.abs(best.d))) best = { d, guide: c };
    }
  }
  return best ? { delta: best.d, guide: best.guide } : { delta: 0, guide: null };
}

export function snapTime(t: number, candidates: number[], pxPerSec: number, thresholdPx: number): SnapResult {
  const r = snapEdges([t], candidates, pxPerSec, thresholdPx);
  return { time: t + r.delta, snapped: r.guide !== null, guide: r.guide };
}

/** Candidate times: 0, playhead, clip edges (excluding ids), markers, beats. */
export function collectCandidates(opts: {
  playhead: number;
  clips: { id: string; start: number; duration: number; beats?: number[] }[];
  exclude: Set<string>;
  markers: number[];
}): number[] {
  const out = [0, opts.playhead, ...opts.markers];
  for (const c of opts.clips) {
    if (opts.exclude.has(c.id)) continue;
    out.push(c.start, c.start + c.duration);
    for (const b of c.beats ?? []) out.push(c.start + b);
  }
  return out;
}

export interface SnapPoint {
  t: number;
  label: string;
}

/** How far a snapped edge has to be pulled before it lets go, compared with catching. */
const RELEASE = 1.5;

/** The snap targets of one gesture, collected once and looked up by binary search. */
export class Snapper {
  private readonly points: SnapPoint[];
  private held: SnapPoint | null = null;

  constructor(points: SnapPoint[]) {
    this.points = [...points].sort((a, b) => a.t - b.t);
  }

  /** The nearest target within `tol` of `t`. */
  private near(t: number, tol: number): SnapPoint | null {
    const i = lowerBound(this.points, t, (p) => p.t);
    const a = this.points[i - 1];
    const b = this.points[i];
    const best = !a ? b : !b ? a : t - a.t <= b.t - t ? a : b;
    return best && Math.abs(best.t - t) <= tol ? best : null;
  }

  /**
   * How far edges that move together have to go so that one of them meets a
   * target. A caught edge is held until it is pulled clearly away.
   */
  snap(edges: readonly number[], pxPerSec: number, reachPx: number): { delta: number; at: SnapPoint | null } {
    const px = FLICKS_PER_SECOND / pxPerSec;
    let best: { d: number; p: SnapPoint } | null = null;
    for (const e of edges) {
      const p = this.near(e, reachPx * px);
      if (p && (!best || Math.abs(p.t - e) < Math.abs(best.d))) best = { d: p.t - e, p };
    }
    if (!best && this.held) {
      for (const e of edges) {
        const d = this.held.t - e;
        if (Math.abs(d) <= reachPx * RELEASE * px && (!best || Math.abs(d) < Math.abs(best.d)))
          best = { d, p: this.held };
      }
    }
    this.held = best?.p ?? null;
    return best ? { delta: best.d, at: best.p } : { delta: 0, at: null };
  }
}
