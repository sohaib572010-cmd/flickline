// The timeline as its parts share it: geometry, snapping, redraws and what a
// gesture draws on top.
import { livePreview } from '../../core/live';
import type { Marker } from '../../core/ipc/model';
import { editing } from '../../core/editingPrefs';
import { allKeyframeTimes } from '../../core/props';
import { fps, project, type ClipState } from '../../core/store/project';
import { playhead } from '../../core/store/playback';
import { setUi, ui } from '../../core/store/ui';
import { FLICKS_PER_SECOND, formatTimecode, frameDuration, snapToFrame } from '../../core/time';
import { HEADER_W, timeToX, xToTime, type LayoutTrack } from './geometry';
import { Snapper, type SnapPoint } from './snapping';
import { t, t as tr } from '../../core/i18n';
import type { Shown } from './shown';

export interface Point {
  x: number;
  y: number;
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
}

export interface Ghost {
  clip: ClipState;
  start: number;
  duration: number;
  y: number;
  h: number;
}

/** What the running gesture draws besides the clips. */
export interface Fx {
  guide?: SnapPoint | null;
  hud?: { x: number; y: number; text: string } | null;
  /** Clips that follow the pointer. */
  ghosts?: Ghost[];
  /** Clips in the hand: they never glide, and pale at their result while a ghost shows them. */
  held?: ReadonlySet<string>;
  marquee?: { x0: number; y0: number; x1: number; y1: number };
  /** Where a new track would go. */
  insertY?: number | null;
  /** What the line stands for (default: a new track). */
  insertLabel?: string;
  /** An edge that can go no further. */
  limit?: { clip: string; edge: 'start' | 'end' } | null;
  /** A clip that would take what is dragged. */
  target?: string | null;
  cut?: { t: number; row: string } | null;
  marker?: Marker;
  razor?: { x: number; y0: number; y1: number } | null;
}

export interface Gesture {
  cursor?: string;
  move(p: Point): void;
  key?(e: KeyboardEvent): boolean;
  end(p: Point): void;
  /** Leaves everything as it was. Also called when something else ended the live edit. */
  cancel(): void;
  /** Which edges scroll the view (default: the horizontal ones). */
  scroll?: 'x' | 'xy' | 'none';
}

export interface Tl {
  readonly el: HTMLElement;
  size(): { w: number; h: number };
  rows(): LayoutTrack[];
  row(track: string): LayoutTrack | undefined;
  shown(): Shown;
  xOf(t: number): number;
  timeAt(x: number): number;
  /** Repaints clips and overlay, or only the overlay. */
  paint(what?: 'overlay'): void;
  /** What is drawn on top now; replaced as a whole. */
  fx: Fx;
  setScroll(x: number, y: number): void;
}

export const fmt = (t: number): string => formatTimecode(t, fps());
/** `+00:00:01:05` */
export const fmtDelta = (t: number): string => `${t < 0 ? '−' : '+'}${fmt(Math.abs(t))}`;
export const secs = (t: number): string => `${(t / FLICKS_PER_SECOND).toFixed(2)} s`;
export const frame = (): number => frameDuration(fps());
export const onFrame = (t: number): number => snapToFrame(t, fps());

export const xOf = (t: number): number => timeToX(t, ui.pxPerSec, ui.scrollX);
export const timeAt = (x: number): number => xToTime(x, ui.pxPerSec, ui.scrollX);
export const px = (t: number): number => (t / FLICKS_PER_SECOND) * ui.pxPerSec;
export const setScrollX = (v: number): void => setUi('scrollX', Math.max(0, v));
export const inClips = (x: number): boolean => x >= HEADER_W;

/** Clips that move with these: linked and grouped ones. */
export function withPartners(ids: Iterable<string>): Set<string> {
  const out = new Set(ids);
  const links = new Set([...out].flatMap((id) => project.clips[id]?.link ?? []));
  for (const g of project.groups) if (g.clips.some((id) => out.has(id))) for (const id of g.clips) out.add(id);
  if (links.size) for (const c of Object.values(project.clips)) if (c.link && links.has(c.link)) out.add(c.id);
  return out;
}

/** Everything an edge can snap to. `extra`: more targets of the gesture itself. */
export function snapPoints(
  exclude: ReadonlySet<string>,
  o: { playhead?: boolean; extra?: SnapPoint[] } = {},
): SnapPoint[] {
  const out: SnapPoint[] = [{ t: 0, label: t('Start') }, ...(o.extra ?? [])];
  for (const c of Object.values(project.clips)) {
    if (exclude.has(c.id)) continue;
    out.push({ t: c.start, label: t('Clip start') }, { t: c.start + c.duration, label: t('Clip end') });
    for (const m of c.markers ?? []) out.push({ t: c.start + m.time, label: m.label || t('Clip marker') });
    if (c.kind.type === 'media') for (const b of c.kind.audio.beats) out.push({ t: c.start + b, label: t('Beat') });
  }
  for (const m of project.markers) {
    out.push({ t: m.time, label: m.label || t('Marker') });
    if (m.duration) out.push({ t: m.time + m.duration, label: `${m.label || t('Marker')} end` });
  }
  if (ui.inPoint !== null) out.push({ t: ui.inPoint, label: t('In') });
  if (ui.outPoint !== null) out.push({ t: ui.outPoint, label: t('Out') });
  if (o.playhead !== false) out.push({ t: playhead(), label: t('Playhead') });
  return out;
}

export const keyPoints = (c: ClipState): SnapPoint[] =>
  allKeyframeTimes(c).map((t) => ({ t: c.start + t, label: tr('Keyframe') }));

/** Snapping as the toolbar, the settings and the Ctrl key want it. */
export function snapping(points: SnapPoint[]): (edges: number[], p: Point) => { delta: number; at: SnapPoint | null } {
  const s = new Snapper(points);
  return (edges, p) =>
    ui.snapping && !p.ctrl ? s.snap(edges, ui.pxPerSec, editing().snapThresholdPx) : { delta: 0, at: null };
}

/** Where a clip is right now, gesture included. */
export function placeOf(id: string): { start: number; duration: number } | null {
  const c = livePreview()?.placements.get(id) ?? project.clips[id];
  return c ? { start: c.start, duration: c.duration } : null;
}
