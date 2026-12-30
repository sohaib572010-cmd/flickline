// Volume line, its keyframes and the fade handles on clips with sound.
import type { AnimF } from '../../../core/props';
import type { Command } from '../../../core/ipc/model';
import { evalF } from '../../../core/props';
import { propCommand } from '../../../core/insert';
import type { ClipState } from '../../../core/store/project';
import { uuidv7 } from '../../../core/util';
import { fracToDb, volumeRail } from '../geometry';
import { onFrame, px, secs, timeAt, xOf, type Gesture, type Point, type Tl } from '../view';
import { t, t as tr } from '../../../core/i18n';
import { beginEdit, useFx } from './run';

const VOLUME = 'kind.audio.volumeDb';

const level = (db: number): string => (db <= -59.5 ? t('Mute') : `${db > 0 ? '+' : ''}${db.toFixed(1)} dB`);
export const volumeOf = (c: ClipState): AnimF | null => (c.kind.type === 'media' ? c.kind.audio.volumeDb : null);

/** The volume keyframe under the pointer. */
export function volumeKeyAt(c: ClipState, p: Point, lineY: (db: number) => number): number {
  return (volumeOf(c)?.keyframes ?? []).findIndex(
    (k) => Math.hypot(p.x - xOf(c.start + k.t), p.y - lineY(k.value)) <= 6,
  );
}

/**
 * Drags the volume line: a keyframe by itself (`key`), or the whole line.
 * `add`: puts a new keyframe under the pointer first.
 */
export function volumeGesture(tl: Tl, p0: Point, clip: ClipState, o: { key?: number; add?: boolean }): Gesture | null {
  const row = tl.row(clip.trackId);
  const a0 = volumeOf(clip);
  if (!row || !a0) return null;
  const [top, bottom] = volumeRail(row);
  const dbAt = (y: number, fine: boolean): number => fracToDb((bottom - y) / Math.max(1, bottom - top), !fine);
  let anim: AnimF = JSON.parse(JSON.stringify(a0)) as AnimF;
  let key = o.key ?? -1;
  if (o.add) {
    const t = Math.max(0, Math.min(clip.duration, onFrame(timeAt(p0.x) - clip.start)));
    const id = uuidv7();
    const value = evalF(a0, t);
    anim = {
      ...anim,
      keyframes: [...(anim.keyframes ?? []), { id, t, value, interp: { type: 'linear' } }].sort((a, b) => a.t - b.t),
    } as AnimF;
    key = (anim.keyframes ?? []).findIndex((k) => k.id === id);
  }
  const base = anim;
  const at0 = Math.max(0, Math.min(clip.duration, timeAt(p0.x) - clip.start));
  const from = key >= 0 ? (base.keyframes?.[key]?.value ?? 0) : evalF(base, at0);
  const fx = useFx(tl);
  const edit = beginEdit(t('Volume'));
  const cap = (db: number): number => Math.round(Math.max(-60, Math.min(20, db)) * 10) / 10;

  const show = (p: Point, next: AnimF, text: string): void => {
    const cmd: Command = propCommand(clip.id, VOLUME, next);
    edit.update([cmd], { overrides: { [clip.id]: { [VOLUME]: next } } });
    fx.set({ held: new Set([clip.id]), hud: { x: p.x, y: p.y, text } });
  };
  if (o.add) show(p0, base, t('Volume  {from}', { from: level(from) }));
  return {
    cursor: 'ns-resize',
    move(p) {
      const db = cap(from + dbAt(p.y, p.ctrl) - dbAt(p0.y, true));
      const value = !p.ctrl && Math.abs(db) < 0.6 ? 0 : db;
      const keys = base.keyframes ?? [];
      let next: AnimF;
      if (key >= 0) {
        // A key stays between its neighbours.
        const lo = (keys[key - 1]?.t ?? -1) + 1;
        const hi = (keys[key + 1]?.t ?? clip.duration + 1) - 1;
        const t0 = keys[key]?.t ?? 0;
        const t = Math.max(lo, Math.min(hi, Math.round(t0 + timeAt(p.x) - timeAt(p0.x))));
        next = { ...base, keyframes: keys.map((k, i) => (i === key ? { ...k, value, t: p.shift ? t0 : t } : k)) };
      } else if (keys.length) {
        next = { ...base, keyframes: keys.map((k) => ({ ...k, value: cap(k.value + value - from) })) };
      } else next = { ...base, base: value };
      show(p, next, t('Volume  {value}', { value: level(value) }));
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

export function fadeGesture(tl: Tl, clip: ClipState, side: 'in' | 'out'): Gesture | null {
  if (clip.kind.type !== 'media') return null;
  const path = side === 'in' ? 'kind.audio.fadeIn' : 'kind.audio.fadeOut';
  const other = side === 'in' ? clip.kind.audio.fadeOut : clip.kind.audio.fadeIn;
  const fx = useFx(tl);
  const edit = beginEdit(side === 'in' ? t('Fade in') : t('Fade out'));
  return {
    cursor: 'ew-resize',
    move(p) {
      const t = timeAt(p.x);
      const len = side === 'in' ? t - clip.start : clip.start + clip.duration - t;
      // Close to the edge means no fade at all.
      const v = px(len) < 3 ? 0 : Math.round(Math.min(len, Math.max(0, clip.duration - other)));
      edit.update([propCommand(clip.id, path, v)], { overrides: { [clip.id]: { [path]: v } } });
      fx.set({
        held: new Set([clip.id]),
        hud: { x: p.x, y: p.y, text: `${side === 'in' ? tr('Fade in') : tr('Fade out')}  ${secs(v)}` },
      });
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}
