// Moving keyframes on the timeline, one or many together.
import type { Command } from '../../../core/ipc/model';
import { animatedProps, getPath } from '../../../core/props';
import { project, type ClipState } from '../../../core/store/project';
import { setUi, ui, type KeyRef } from '../../../core/store/ui';
import { fmt, fmtDelta, onFrame, snapPoints, snapping, timeAt, type Gesture, type Point, type Tl } from '../view';
import { t } from '../../../core/i18n';
import { beginEdit, useFx } from './run';

export interface Key {
  id: string;
  t: number;
}

export const keysOf = (c: ClipState, path: string): Key[] =>
  (getPath(c, path) as { keyframes?: Key[] } | undefined)?.keyframes ?? [];

/** All keyframes of a clip at one moment. */
export const keysAt = (c: ClipState, t: number): KeyRef[] =>
  animatedProps(c).flatMap((p) =>
    keysOf(c, p.path)
      .filter((k) => Math.abs(k.t - t) < 2)
      .map((k) => ({ clip: c.id, path: p.path, id: k.id })),
  );

export const sameKey = (a: KeyRef, b: KeyRef): boolean => a.id === b.id && a.path === b.path && a.clip === b.clip;

/** Selects by click: plain replaces, Ctrl/Shift toggles. A drag takes the whole selection along. */
export function pickKeys(refs: KeyRef[], p: Point): void {
  const cur = ui.selectedKeys;
  const all = refs.every((r) => cur.some((k) => sameKey(k, r)));
  if (p.ctrl || p.shift)
    setUi(
      'selectedKeys',
      all
        ? cur.filter((k) => !refs.some((r) => sameKey(k, r)))
        : [...cur, ...refs.filter((r) => !cur.some((k) => sameKey(k, r)))],
    );
  else if (!all) setUi('selectedKeys', refs);
}

export function keyframeGesture(tl: Tl, p0: Point, at: number): Gesture {
  const items = ui.selectedKeys.flatMap((r) => {
    const clip = project.clips[r.clip];
    const key = clip && keysOf(clip, r.path).find((k) => k.id === r.id);
    return clip && key ? [{ ...r, clip, t: key.t }] : [];
  });
  const lo = Math.max(...items.map((k) => -k.t));
  const hi = Math.min(...items.map((k) => k.clip.duration - k.t));
  const t0 = timeAt(p0.x);
  const moving = new Set(items.map((k) => k.clip.start + k.t));
  const others = items.flatMap((k) =>
    animatedProps(k.clip).flatMap((a) =>
      keysOf(k.clip, a.path).map((x) => ({ t: k.clip.start + x.t, label: t('Keyframe') })),
    ),
  );
  const snap = snapping(snapPoints(new Set(), { extra: others.filter((o) => !moving.has(o.t)) }));
  const fx = useFx(tl);
  const edit = beginEdit(items.length > 1 ? t('Move keyframes') : t('Move keyframe'));
  return {
    cursor: 'ew-resize',
    move(p) {
      const raw = at + timeAt(p.x) - t0;
      const s = snap([raw], p);
      const d = Math.round(Math.max(lo, Math.min(hi, (s.at ? s.at.t : onFrame(raw)) - at)));
      // Front runners first, so that no key lands on one that is still to move.
      const order = [...items].sort((a, b) => (d > 0 ? b.t - a.t : a.t - b.t));
      const commands = d
        ? order.map((k): Command => ({
            type: 'moveKeyframe',
            clip: k.clip.id,
            path: k.path,
            keyframe: k.id,
            t: k.t + d,
          }))
        : [];
      edit.update(commands, { layout: true });
      fx.set({
        held: new Set(items.map((k) => k.clip.id)),
        guide: s.at,
        hud: { x: p.x, y: p.y, text: t('Keyframe  {d}   {d2}', { d: fmt(at + d), d2: fmtDelta(d) }) },
      });
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}
