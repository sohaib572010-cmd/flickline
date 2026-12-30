// Geometry of canvas gestures: pure functions in canvas pixels.
import type { Vec2 } from '../../core/ipc/model';
import { rotate, type SceneLayer } from '../../core/scene';

/** What a gesture starts from, per clip. */
export interface Start {
  cx: number;
  cy: number;
  w: number;
  h: number;
  rot: number;
  /** Signed scale as stored. */
  scale: Vec2;
}

export interface Placed {
  cx: number;
  cy: number;
  scale: Vec2;
  rot: number;
}

export const MIN_PX = 8;

const sub = (a: Vec2, b: Vec2): Vec2 => ({ x: a.x - b.x, y: a.y - b.y });
const dot = (a: Vec2, b: Vec2): number => a.x * b.x + a.y * b.y;

/** How far the pointer went from `from` to `p`, seen from `anchor`: 1 = nowhere. */
export function factor(anchor: Vec2, from: Vec2, p: Vec2): number {
  const d0 = sub(from, anchor);
  const len = dot(d0, d0);
  return len < 1e-6 ? 1 : dot(sub(p, anchor), d0) / len;
}

/** Keeps the smallest side of the picture visible. */
export const minFactor = (s: Pick<Start, 'w' | 'h'>): number =>
  Math.min(1, MIN_PX / Math.max(1e-3, Math.min(s.w, s.h)));

/** Scales one picture by `k` around `anchor` (both axes: its shape stays). */
export function scaleAround(s: Start, anchor: Vec2, k: number): Placed {
  return {
    cx: anchor.x + (s.cx - anchor.x) * k,
    cy: anchor.y + (s.cy - anchor.y) * k,
    scale: { x: s.scale.x * k, y: s.scale.y * k },
    rot: s.rot,
  };
}

/** Turns one picture by `deg` around `anchor`. */
export function rotateAround(s: Start, anchor: Vec2, deg: number): Placed {
  const p = rotate(s.cx - anchor.x, s.cy - anchor.y, deg);
  return { cx: anchor.x + p.x, cy: anchor.y + p.y, scale: { ...s.scale }, rot: s.rot + deg };
}

/** A corner or edge of the picture; `sx, sy` in -1, 0, 1. */
export function anchorOf(s: Pick<Start, 'cx' | 'cy' | 'w' | 'h' | 'rot'>, sx: number, sy: number): Vec2 {
  const p = rotate((sx * s.w) / 2, (sy * s.h) / 2, s.rot);
  return { x: s.cx + p.x, y: s.cy + p.y };
}

/** Drags a corner to `p`. `fixed`: the opposite corner stays, else the centre. */
export function dragCorner(s: Start, sx: number, sy: number, from: Vec2, p: Vec2, fixed: boolean): Placed {
  const anchor = fixed ? anchorOf(s, -sx, -sy) : { x: s.cx, y: s.cy };
  return scaleAround(s, anchor, Math.max(minFactor(s), factor(anchor, from, p)));
}

/** Drags an edge: stretches one axis. */
export function dragEdge(s: Start, sx: number, sy: number, from: Vec2, p: Vec2, fixed: boolean): Placed {
  const anchor = fixed ? anchorOf(s, -sx, -sy) : { x: s.cx, y: s.cy };
  const a = rotate(from.x - anchor.x, from.y - anchor.y, -s.rot);
  const b = rotate(p.x - anchor.x, p.y - anchor.y, -s.rot);
  const [a0, b0, size] = sx ? [a.x, b.x, s.w] : [a.y, b.y, s.h];
  const k = Math.max(Math.min(1, MIN_PX / Math.max(1e-3, size)), Math.abs(a0) < 1e-6 ? 1 : b0 / a0);
  const c = fixed ? rotate((sx * size * (k - 1)) / 2, (sy * size * (k - 1)) / 2, s.rot) : { x: 0, y: 0 };
  return {
    cx: s.cx + c.x,
    cy: s.cy + c.y,
    scale: sx ? { x: s.scale.x * k, y: s.scale.y } : { x: s.scale.x, y: s.scale.y * k },
    rot: s.rot,
  };
}

/** Degrees turned from `from` to `p` around `c`, in -180..180. */
export function turned(c: Vec2, from: Vec2, p: Vec2): number {
  const d = ((Math.atan2(p.y - c.y, p.x - c.x) - Math.atan2(from.y - c.y, from.x - c.x)) * 180) / Math.PI;
  return ((d + 540) % 360) - 180;
}

/** Shift: steps of 15°; otherwise the multiples of 45° hold on within 3°. */
export function snapAngle(deg: number, mode: 'snap' | 'step' | 'free'): number {
  if (mode === 'step') return Math.round(deg / 15) * 15;
  const near = Math.round(deg / 45) * 45;
  if (mode === 'snap' && Math.abs(deg - near) <= 3) return near;
  return Math.round(deg * 10) / 10;
}

export const startOf = (l: SceneLayer, scale: Vec2): Start => ({
  cx: l.cx,
  cy: l.cy,
  w: l.w,
  h: l.h,
  rot: l.rot,
  scale,
});

/** Size of the ellipse/box handle cursor for a turned handle. */
export function resizeCursor(sx: number, sy: number, rot: number): string {
  const a = ((Math.atan2(sy, sx) * 180) / Math.PI + rot + 360) % 180;
  const names = ['ew-resize', 'nwse-resize', 'ns-resize', 'nesw-resize'];
  return names[Math.round(a / 45) % 4] ?? 'move';
}
