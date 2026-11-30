// Snapping engine (PLAN §15): nearest candidate time within a pixel threshold.
import { FLICKS_PER_SECOND } from '../../core/time';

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
