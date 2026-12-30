// Helpers to read and write clip properties, including animatable values
// with CapCut keyframe semantics (PLAN §17.2): when a property already has
// keyframes, changing it writes a keyframe at the playhead.
import type { Clip, Command, Interp, Vec2 } from './ipc/model';
import { run, seek } from './actions';
import { liveOnly, liveValue, mergeSteps, type LiveStep } from './live';
import { getPath, patchAt } from './path';
import { fps, project, type ClipState } from './store/project';
import { ui } from './store/ui';
import { frameDuration } from './time';
import { uuidv7 } from './util';
import { applyInterp } from './easing';
import { t, t as tr } from './i18n';
import { panelTime, playhead } from './store/playback';

export interface AnimF {
  base: number;
  keyframes?: { id: string; t: number; value: number; interp?: Interp }[];
}
export interface AnimV {
  base: Vec2;
  keyframes?: { id: string; t: number; value: Vec2; interp?: Interp; spatial?: { in: Vec2; out: Vec2 } }[];
}

export { getPath, patchAt };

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

/**
 * A point on a cubic path by share of its length, so that speed follows the
 * timing curve and not the shape (`cl_model::anim::spatial`).
 */
export function alongPath(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: number): Vec2 {
  const n = 24;
  const at = (u: number): Vec2 => {
    const v = 1 - u;
    const [a, b, c, d] = [v * v * v, 3 * v * v * u, 3 * v * u * u, u * u * u];
    return { x: p0.x * a + p1.x * b + p2.x * c + p3.x * d, y: p0.y * a + p1.y * b + p2.y * c + p3.y * d };
  };
  if (t < 0 || t > 1) return { x: p0.x + (p3.x - p0.x) * t, y: p0.y + (p3.y - p0.y) * t };
  const len = [0];
  let last = p0;
  for (let i = 1; i <= n; i++) {
    const q = at(i / n);
    len.push((len[i - 1] ?? 0) + Math.hypot(q.x - last.x, q.y - last.y));
    last = q;
  }
  const want = (len[n] ?? 0) * t;
  const found = len.findIndex((l) => l >= want);
  const i = Math.min(n, Math.max(1, found < 0 ? n : found));
  const before = len[i - 1] ?? 0;
  const step = (len[i] ?? 0) - before;
  return at((i - 1 + (step > 0 ? (want - before) / step : 0)) / n);
}

const plus = (a: Vec2, b?: Vec2): Vec2 => ({ x: a.x + (b?.x ?? 0), y: a.y + (b?.y ?? 0) });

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
      if (x.spatial || y.spatial)
        return alongPath(x.value, plus(x.value, x.spatial?.out), plus(y.value, y.spatial?.in), y.value, p);
      return { x: x.value.x + (y.value.x - x.value.x) * p, y: x.value.y + (y.value.y - x.value.y) * p };
    }
  }
  const last = k[k.length - 1]?.value ?? a.base;
  return { x: last.x, y: last.y };
}

/** Which way a position moves at `t` (`Animatable::direction`). */
export function directionV(a: AnimV | undefined, t: number): Vec2 {
  const k = a?.keyframes ?? [];
  const [first, last] = [k[0], k[k.length - 1]];
  if (!first || !last) return { x: 0, y: 0 };
  const d = Math.min(7_056_000, Math.max(1, Math.trunc((last.t - first.t) / 1000)));
  const at = Math.min(last.t, Math.max(first.t, t));
  const p = evalV(a, Math.min(last.t, at + d));
  const q = evalV(a, Math.max(first.t, at - d));
  return { x: p.x - q.x, y: p.y - q.y };
}

/** Clip-relative time of timeline time `at` (default: the playhead). */
export const localTime = (c: Clip, at = playhead()): number =>
  Math.round(Math.max(0, Math.min(c.duration, at - c.start)));

/** Half a project frame: two keyframes closer than this are the same one. */
const kfTolerance = (): number => frameDuration(fps()) / 2;

export type KfStateOf = 'none' | 'animated' | 'at';
export function kfState(a: AnimF | AnimV | undefined, t: number): KfStateOf {
  const k = a?.keyframes ?? [];
  if (!k.length) return 'none';
  const tol = kfTolerance();
  return k.some((x) => Math.abs(x.t - t) < tol) ? 'at' : 'animated';
}

/** The command that sets an animatable at clip time `t`: a keyframe if it has any, else its base. */
export function animCommand(c: Clip, path: string, value: number | Vec2, t: number): Command {
  const a = getPath(c, path) as AnimF | AnimV | undefined;
  // A keyframe within half a frame is the one being edited.
  const at = a?.keyframes?.find((k) => Math.abs(k.t - t) < kfTolerance())?.t ?? t;
  return a?.keyframes?.length
    ? { type: 'setKeyframe', clip: c.id, path, t: at, value, interp: null }
    : { type: 'setClipProps', id: c.id, patch: patchAt(`${path}.base`, value) };
}

/** Sets an animatable value (keyframe if animated, base otherwise). */
export async function setAnim(c: Clip, path: string, value: number | Vec2): Promise<void> {
  await run(animCommand(c, path, value, localTime(c)), true);
}

/** Gesture step for an animatable; `at` = the playhead when the gesture began. */
export const animStep = (c: Clip, path: string, value: number | Vec2, at: number): LiveStep => ({
  commands: [animCommand(c, path, value, localTime(c, at))],
  overrides: { [c.id]: { [path]: value } },
});

/** Gesture step for a plain property. */
export const propStep = (c: Clip, path: string, value: unknown): LiveStep => ({
  commands: [{ type: 'setClipProps', id: c.id, patch: patchAt(path, value) }],
  overrides: { [c.id]: { [path]: value } },
});

// ---------------------------------------------------------------- several clips

/** `c` and, when it is selected, every other selected clip that has this property. */
export function targets(c: Clip, path: string): Clip[] {
  if (ui.selection.length < 2 || !ui.selection.includes(c.id)) return [c];
  const root = path.slice(0, path.lastIndexOf('.'));
  return ui.selection
    .map((id): ClipState | undefined => project.clips[id])
    .filter((x): x is ClipState => {
      if (!x || (x.id !== c.id && project.tracks[x.trackId]?.locked)) return false;
      // Optional properties are absent until they are set; their owner is not.
      return x.id === c.id || getPath(x, path) !== undefined || (root !== 'kind' && getPath(x, root) !== undefined);
    });
}

/** Whether the selected clips differ in this property. */
export function mixed(c: Clip, path: string): boolean {
  const ts = targets(c, path);
  if (ts.length < 2) return false;
  const shown = (x: Clip): string => {
    const v = getPath(x, path);
    if (v && typeof v === 'object' && 'base' in v)
      return JSON.stringify(typeof v.base === 'number' ? shownF(x, path) : shownV(x, path));
    return JSON.stringify(liveValue(x, path) ?? null);
  };
  const first = shown(c);
  return ts.some((x) => shown(x) !== first);
}

/** `animStep` for all targets. With `delta`, each keeps its distance to the others. */
export function animStepAll(c: Clip, path: string, value: number, at: number, delta?: number): LiveStep {
  return mergeSteps(
    ...targets(c, path).map((x) => {
      const a = getPath(x, path) as AnimF | undefined;
      const v = delta === undefined || x.id === c.id ? value : evalF(a, localTime(x, at)) + delta;
      return animStep(x, path, v, at);
    }),
  );
}
export const vecStepAll = (c: Clip, path: string, value: (x: Clip) => Vec2, at: number): LiveStep =>
  mergeSteps(...targets(c, path).map((x) => animStep(x, path, value(x), at)));

export function propStepAll(c: Clip, path: string, value: unknown, delta?: number): LiveStep {
  return mergeSteps(
    ...targets(c, path).map((x) => {
      const own = getPath(x, path);
      const v = delta === undefined || x.id === c.id || typeof own !== 'number' ? value : own + delta;
      return propStep(x, path, v);
    }),
  );
}

/** Another property's keyframes at the same times of this clip, with ids of their own. */
export const freshKeys = <T extends { id: string; t: number }>(c: Clip, keys: T[]): T[] =>
  keys.filter((k) => k.t <= c.duration).map((k) => ({ ...k, id: uuidv7() }));

/** Runs the commands of a step as one undo step. */
export async function runStep(label: string, s: LiveStep): Promise<boolean> {
  const [only] = s.commands;
  if (!only) return false;
  return run(s.commands.length === 1 ? only : { type: 'batch', label, commands: s.commands }, true);
}
export const setPropAll = (c: Clip, path: string, value: unknown): Promise<boolean> =>
  runStep(t('Change properties'), propStepAll(c, path, value));
export const setAnimAll = (c: Clip, path: string, value: number | Vec2): Promise<boolean> =>
  runStep(t('Change properties'), mergeSteps(...targets(c, path).map((x) => animStep(x, path, value, playhead()))));

/** Current value of an animatable number: the running gesture's, or evaluated at the playhead. */
export function shownF(c: Clip, path: string): number {
  const a = getPath(c, path) as AnimF | undefined;
  // A gesture shows one value, or the whole curve it is bending.
  const v = liveOnly<number | AnimF>(c.id, path);
  if (typeof v === 'number') return v;
  return evalF(v ?? a, (v ?? a)?.keyframes?.length ? localTime(c, panelTime()) : 0);
}
export function shownV(c: Clip, path: string): Vec2 {
  const a = getPath(c, path) as AnimV | undefined;
  const v = liveOnly<Vec2>(c.id, path);
  return v ? { x: v.x, y: v.y } : evalV(a, a?.keyframes?.length ? localTime(c, panelTime()) : 0);
}

/** Toggles a keyframe at the playhead for an animatable property. */
export async function toggleKeyframe(c: Clip, path: string): Promise<void> {
  const a = getPath(c, path) as AnimF | AnimV | undefined;
  if (!a) return;
  const t = localTime(c);
  const tol = kfTolerance();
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
  if (commands.length) await run({ type: 'batch', label: tr('Add keyframes'), commands });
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
  'kind.visual.position': t('Position'),
  'kind.visual.scale': t('Scale'),
  'kind.visual.rotation': t('Rotation'),
  'kind.visual.opacity': t('Opacity'),
  'kind.audio.volumeDb': t('Volume'),
  'kind.audio.pan': t('Pan'),
  'kind.mask.center': t('Mask position'),
  'kind.mask.size': t('Mask size'),
  'kind.mask.rotation': t('Mask rotation'),
  'kind.mask.feather': t('Mask feather'),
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
          label: PROP_LABELS[path] ?? tr(last.replace(/([A-Z])/g, ' $1').replace(/^./, (s) => s.toUpperCase())),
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
