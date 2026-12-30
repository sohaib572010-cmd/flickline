// Pure timeline geometry: track layout, time<->x, culling and hit testing.
import type { TrackKind } from '../../core/ipc/model';
import { FLICKS_PER_SECOND } from '../../core/time';
import { lowerBound } from '../../core/util';

export const RULER_H = 28;
export const HEADER_W = 148;
/** Thickness of the timeline's overlay scroll bars (px; = .tl-scroll in timeline.css). */
export const SCROLLBAR = 10;
export const TRACK_GAP = 6;
export const EDGE_PX = 6;

export interface LayoutTrack {
  id: string;
  kind: TrackKind;
  isMain: boolean;
  y: number;
  /** Height of the clips. */
  h: number;
  /** Open keyframe lanes below the clips. */
  lanes?: number;
  /** A track that a running gesture would make: only a line until then. */
  virtual?: boolean;
}

/** Height of one keyframe lane. */
export const LANE_H = 18;
export const MIN_TRACK_H = 24;
export const MAX_TRACK_H = 160;

/** Height of a row with its keyframe lanes. */
export const rowH = (t: Pick<LayoutTrack, 'h' | 'lanes'>): number => t.h + (t.lanes ?? 0) * LANE_H;

export interface LayoutClip {
  id: string;
  start: number;
  duration: number;
}

export function trackHeight(kind: TrackKind, isMain: boolean): number {
  if (isMain) return 66;
  switch (kind) {
    case 'video':
      return 52;
    case 'audio':
      return 46;
    default:
      return 30;
  }
}

/**
 * Lays tracks out top-to-bottom. When content is shorter than the viewport
 * the stack is positioned so the main track sits at ~58% of the height
 * (CapCut keeps the main track near the middle with room above).
 */
export function layoutTracks(
  tracks: { id: string; kind: TrackKind; isMain: boolean; height?: number | null; lanes?: number }[],
  viewportH: number,
  scrollY: number,
): { tracks: LayoutTrack[]; contentH: number } {
  const out: LayoutTrack[] = [];
  let y = 0;
  let mainY = 0;
  for (const t of tracks) {
    const h = t.height ? Math.max(MIN_TRACK_H, Math.min(MAX_TRACK_H, t.height)) : trackHeight(t.kind, t.isMain);
    if (t.isMain) mainY = y;
    const row: LayoutTrack = { id: t.id, kind: t.kind, isMain: t.isMain, y, h, lanes: t.lanes ?? 0 };
    out.push(row);
    y += rowH(row) + TRACK_GAP;
  }
  const contentH = y;
  const avail = viewportH - RULER_H;
  let offset = RULER_H + 10 - scrollY;
  if (contentH < avail - 20) {
    const desiredMain = RULER_H + avail * 0.58 - trackHeight('video', true) / 2;
    offset = Math.max(RULER_H + 10, Math.min(desiredMain - mainY, RULER_H + avail - contentH - 10));
  }
  for (const t of out) t.y += offset;
  return { tracks: out, contentH };
}

export const timeToX = (t: number, pxPerSec: number, scrollX: number): number =>
  (t / FLICKS_PER_SECOND) * pxPerSec - scrollX + HEADER_W;
export const xToTime = (x: number, pxPerSec: number, scrollX: number): number =>
  Math.round(((x - HEADER_W + scrollX) / pxPerSec) * FLICKS_PER_SECOND);

/** Maps dB (-60..+20) to normalized height [0..1] on a clip's volume rail (0 dB ≈ 0.65). */
export function dbToFrac(db: number): number {
  const c = Math.max(-60, Math.min(20, db));
  if (c >= 0) return 0.65 + (c / 20) * 0.35;
  return 0.65 * Math.pow(1 + c / 60, 1.5);
}

/** Inverse of `dbToFrac`, rounded to 0.1 dB with a soft magnetic snap at 0.0 dB. */
export function fracToDb(frac: number, snapZero = true): number {
  const f = Math.max(0, Math.min(1, frac));
  let db = f >= 0.65 ? ((f - 0.65) / 0.35) * 20 : -60 * (1 - Math.pow(f / 0.65, 2 / 3));
  if (snapZero && Math.abs(db) < 0.6) db = 0;
  return Math.round(Math.max(-60, Math.min(20, db)) * 10) / 10;
}

/** Vertical bounds [top, bottom] of the interactive volume rail inside a track lane. */
export function volumeRail(lt: LayoutTrack): [number, number] {
  return lt.kind === 'audio' ? [lt.y + 16, lt.y + lt.h - 4] : [lt.y + 18, lt.y + lt.h - 4];
}

/** Canvas Y coordinate of a clip's volume rubber-band line. */
export function volumeLineY(lt: LayoutTrack, db: number): number {
  const [top, bot] = volumeRail(lt);
  return bot - dbToFrac(db) * (bot - top);
}

/** Clips of a sorted track overlapping [t0, t1). */
export function visibleRange<T extends LayoutClip>(clips: readonly T[], t0: number, t1: number): T[] {
  // Clips are sorted and non-overlapping: the first visible clip is the one
  // before the first clip starting at/after t0.
  let i = lowerBound(clips, t0, (c) => c.start);
  if (i > 0) i--;
  const out: T[] = [];
  for (; i < clips.length; i++) {
    const c = clips[i];
    if (!c) break;
    if (c.start >= t1) break;
    if (c.start + c.duration > t0) out.push(c);
  }
  return out;
}

export type Hit =
  | { kind: 'ruler'; time: number }
  | { kind: 'clip'; clipId: string; trackId: string; part: 'body' | 'start' | 'end' }
  | { kind: 'track'; trackId: string; time: number }
  | { kind: 'empty'; time: number; above: boolean };

export function trackAt(tracks: LayoutTrack[], y: number): LayoutTrack | undefined {
  return tracks.find((t) => y >= t.y && y < t.y + t.h);
}

export function hitTest(
  x: number,
  y: number,
  tracks: LayoutTrack[],
  clipsOf: (trackId: string) => readonly LayoutClip[],
  pxPerSec: number,
  scrollX: number,
): Hit {
  const time = xToTime(x, pxPerSec, scrollX);
  if (y < RULER_H) return { kind: 'ruler', time };
  const tr = trackAt(tracks, y);
  if (!tr) {
    const first = tracks[0];
    return { kind: 'empty', time, above: first ? y < first.y : true };
  }
  const slop = (EDGE_PX / pxPerSec) * FLICKS_PER_SECOND;
  for (const c of visibleRange(clipsOf(tr.id), time - slop, time + slop)) {
    const x0 = timeToX(c.start, pxPerSec, scrollX);
    const x1 = timeToX(c.start + c.duration, pxPerSec, scrollX);
    if (x < x0 - 2 || x > x1 + 2) continue;
    const w = x1 - x0;
    const edge = Math.min(EDGE_PX, w / 4);
    if (x - x0 <= edge) return { kind: 'clip', clipId: c.id, trackId: tr.id, part: 'start' };
    if (x1 - x <= edge) return { kind: 'clip', clipId: c.id, trackId: tr.id, part: 'end' };
    return { kind: 'clip', clipId: c.id, trackId: tr.id, part: 'body' };
  }
  return { kind: 'track', trackId: tr.id, time };
}

/** Ruler tick spacing (seconds) for a zoom level: label every ~100px. */
export function rulerStep(pxPerSec: number, fpsValue: number): { major: number; minor: number } {
  const steps = [
    1 / fpsValue,
    2 / fpsValue,
    5 / fpsValue,
    10 / fpsValue,
    0.5,
    1,
    2,
    5,
    10,
    15,
    30,
    60,
    120,
    300,
    600,
    1800,
    3600,
  ];
  const major = steps.find((s) => s * pxPerSec >= 90) ?? 3600;
  const minorCandidates = steps.filter((s) => s < major && s * pxPerSec >= 9);
  const minor = minorCandidates.find((s) => Math.abs(major / s - Math.round(major / s)) < 1e-6) ?? major;
  return { major, minor };
}

/** Wheel movement in pixels, whatever unit the device reports it in. */
export function wheelDelta(
  e: Pick<WheelEvent, 'deltaX' | 'deltaY' | 'deltaMode'>,
  page: { w: number; h: number },
): { x: number; y: number } {
  const [kx, ky] = e.deltaMode === 1 ? [16, 16] : e.deltaMode === 2 ? [page.w, page.h] : [1, 1];
  return { x: e.deltaX * kx, y: e.deltaY * ky };
}
