// Helpers to read and write clip properties, including animatable values
// with CapCut keyframe semantics (PLAN §17.2): when a property already has
// keyframes, changing it writes a keyframe at the playhead.
import type { Clip, Interp, Vec2 } from './ipc/model';
import { run, seek } from './actions';
import { applyInterp } from './easing';
import { playhead } from './store/playback';

export interface AnimF {
  base: number;
  keyframes?: { id: string; t: number; value: number; interp?: Interp }[];
}
export interface AnimV {
  base: Vec2;
  keyframes?: { id: string; t: number; value: Vec2; interp?: Interp }[];
}

/** Reads a dotted path from an object. */
export function getPath(obj: unknown, path: string): unknown {
  let cur: unknown = obj;
  for (const seg of path.split('.')) {
    if (cur === null || typeof cur !== 'object') return undefined;
    cur = (cur as Record<string, unknown>)[seg];
  }
  return cur;
}

/** Builds a merge patch `{a: {b: value}}` from a dotted path. */
export function patchAt(path: string, value: unknown): unknown {
  return path
    .split('.')
    .reverse()
    .reduce<unknown>((acc, seg) => ({ [seg]: acc }), value);
}

const ease = (t: number, interp?: Interp): number => applyInterp(interp, t);

/** Evaluates an animatable at clip-relative time (same rules as `cl_model::anim`). */
export function evalF(a: AnimF | undefined, t: number): number {
  if (!a) return 0;
  const k = a.keyframes ?? [];
  const first = k[0];
  if (!first) return a.base;
  if (t <= first.t) return first.value;
  for (let i = 0; i + 1 < k.length; i++) {
    const x = k[i];
    const y = k[i + 1];
    if (x && y && t < y.t) {
      const p = ease((t - x.t) / Math.max(1, y.t - x.t), x.interp);
      return x.interp?.type === 'hold' ? x.value : x.value + (y.value - x.value) * p;
    }
  }
  return k[k.length - 1]?.value ?? a.base;
}

export function evalV(a: AnimV | undefined, t: number): Vec2 {
  if (!a) return { x: 0, y: 0 };
  const k = a.keyframes ?? [];
  const first = k[0];
  if (!first) return { x: a.base.x, y: a.base.y };
  if (t <= first.t) return { x: first.value.x, y: first.value.y };
  for (let i = 0; i + 1 < k.length; i++) {
    const x = k[i];
    const y = k[i + 1];
    if (x && y && t < y.t) {
      if (x.interp?.type === 'hold') return { x: x.value.x, y: x.value.y };
      const p = ease((t - x.t) / Math.max(1, y.t - x.t), x.interp);
      return { x: x.value.x + (y.value.x - x.value.x) * p, y: x.value.y + (y.value.y - x.value.y) * p };
    }
  }
  const last = k[k.length - 1]?.value ?? a.base;
  return { x: last.x, y: last.y };
}

export const localTime = (c: Clip): number => Math.round(Math.max(0, Math.min(c.duration, playhead() - c.start)));

export type KfStateOf = 'none' | 'animated' | 'at';
export function kfState(a: AnimF | AnimV | undefined, t: number): KfStateOf {
  const k = a?.keyframes ?? [];
  if (!k.length) return 'none';
  const tol = 0.02 * 705_600_000;
  return k.some((x) => Math.abs(x.t - t) < tol) ? 'at' : 'animated';
}

/** Sets an animatable value (keyframe if animated, base otherwise). */
export async function setAnim(c: Clip, path: string, value: number | Vec2): Promise<void> {
  const a = getPath(c, path) as AnimF | AnimV | undefined;
  if (a?.keyframes?.length) {
    await run({ type: 'setKeyframe', clip: c.id, path, t: localTime(c), value, interp: null }, true);
  } else {
    await run({ type: 'setClipProps', id: c.id, patch: patchAt(`${path}.base`, value) }, true);
  }
}

/** Toggles a keyframe at the playhead for an animatable property. */
export async function toggleKeyframe(c: Clip, path: string): Promise<void> {
  const a = getPath(c, path) as AnimF | AnimV | undefined;
  if (!a) return;
  const t = localTime(c);
  const tol = 0.02 * 705_600_000;
  const at = (a.keyframes ?? []).find((k) => Math.abs(k.t - t) < tol);
  if (at) {
    await run({ type: 'removeKeyframe', clip: c.id, path, keyframe: at.id });
    return;
  }
  const value = typeof a.base === 'number' ? evalF(a as AnimF, t) : evalV(a as AnimV, t);
  await run({ type: 'setKeyframe', clip: c.id, path, t, value, interp: null });
}

/** Seeks to the previous/next keyframe of a property. */
export function adjacentKeyframe(c: Clip, path: string, dir: 1 | -1): number | null {
  const a = getPath(c, path) as AnimF | AnimV | undefined;
  const t = localTime(c);
  const ks = (a?.keyframes ?? []).map((k) => k.t);
  const k = dir > 0 ? ks.find((x) => x > t + 1) : [...ks].reverse().find((x) => x < t - 1);
  return k === undefined ? null : c.start + k;
}

export function setProp(c: Clip, path: string, value: unknown): Promise<boolean> {
  return run({ type: 'setClipProps', id: c.id, patch: patchAt(path, value) }, true);
}

/** Sorted clip-relative times of every keyframe on any animatable property of `c`. */
export function allKeyframeTimes(c: Clip): number[] {
  const out = new Set<number>();
  const visit = (o: unknown): void => {
    if (!o || typeof o !== 'object') return;
    if (Array.isArray(o)) {
      o.forEach(visit);
      return;
    }
    const rec = o as Record<string, unknown>;
    if ('base' in rec && Array.isArray(rec.keyframes)) for (const k of rec.keyframes as { t: number }[]) out.add(k.t);
    else for (const v of Object.values(rec)) visit(v);
  };
  visit(c.kind);
  return [...out].sort((a, b) => a - b);
}

/** Transform properties keyed by "Add keyframe" (Shift+=, PLAN §18). */
export const TRANSFORM_PATHS = [
  'kind.visual.position',
  'kind.visual.scale',
  'kind.visual.rotation',
  'kind.visual.opacity',
] as const;

/** Keys every transform property of `c` at the playhead with its current value (one undo step). */
export async function addTransformKeyframes(c: Clip): Promise<void> {
  const t = localTime(c);
  const commands = TRANSFORM_PATHS.flatMap((path) => {
    const a = getPath(c, path) as AnimF | AnimV | undefined;
    if (!a) return [];
    const value = typeof a.base === 'number' ? evalF(a as AnimF, t) : evalV(a as AnimV, t);
    return [{ type: 'setKeyframe' as const, clip: c.id, path, t, value, interp: null }];
  });
  if (commands.length) await run({ type: 'batch', label: 'Add keyframes', commands });
}

/** Moves the playhead to the previous/next keyframe of any property of `c`. */
export function jumpToKeyframe(c: Clip, dir: 1 | -1): void {
  const t = localTime(c);
  const ks = allKeyframeTimes(c);
  const k = dir > 0 ? ks.find((x) => x > t + 1) : [...ks].reverse().find((x) => x < t - 1);
  if (k !== undefined) seek(c.start + k);
}

/** An animated (keyframed) property of a clip. */
export interface AnimatedProp {
  path: string;
  label: string;
  vec: boolean;
}

const PROP_LABELS: Record<string, string> = {
  'kind.visual.position': 'Position',
  'kind.visual.scale': 'Scale',
  'kind.visual.rotation': 'Rotation',
  'kind.visual.opacity': 'Opacity',
  'kind.audio.volumeDb': 'Volume',
  'kind.audio.pan': 'Pan',
  'kind.mask.center': 'Mask position',
  'kind.mask.size': 'Mask size',
  'kind.mask.rotation': 'Mask rotation',
  'kind.mask.feather': 'Mask feather',
};

/** Every keyframed property of `c` with a dotted path (array items by index). */
export function animatedProps(c: Clip): AnimatedProp[] {
  const out: AnimatedProp[] = [];
  const visit = (o: unknown, path: string): void => {
    if (!o || typeof o !== 'object') return;
    if (Array.isArray(o)) {
      o.forEach((v, i) => visit(v, `${path}.${i}`));
      return;
    }
    const rec = o as Record<string, unknown>;
    if ('base' in rec && Array.isArray(rec.keyframes)) {
      if (rec.keyframes.length) {
        const last = path.split('.').pop() ?? path;
        out.push({
          path,
          label: PROP_LABELS[path] ?? last.replace(/([A-Z])/g, ' $1').replace(/^./, (s) => s.toUpperCase()),
          vec: typeof rec.base === 'object',
        });
      }
      return;
    }
    for (const [k, v] of Object.entries(rec)) visit(v, `${path}.${k}`);
  };
  visit(c.kind, 'kind');
  return out;
}
