// Placing pictures on the canvas: align, fit, fill, order, reset. Works on
// real sizes and writes keyframes where a property has them.
import { run, selectedClips } from './actions';
import type { Command, TrackTarget, Vec2 } from './ipc/model';
import { animCommand, localTime, shownV } from './props';
import { boundsOf, canvasH, canvasW, layerOf, visualOf, type SceneLayer } from './scene';
import { t } from './i18n';
import { clipsOf, project, type ClipState } from './store/project';

const POS = 'kind.visual.position';
const SCALE = 'kind.visual.scale';

export const toPosition = (cx: number, cy: number): Vec2 => ({
  x: (2 * cx) / Math.max(1, canvasW()) - 1,
  y: (2 * cy) / Math.max(1, canvasH()) - 1,
});

async function each(label: string, f: (l: SceneLayer, c: ClipState) => Command[]): Promise<void> {
  const commands = selectedClips().flatMap((c) => {
    const l = layerOf(c);
    return l && !l.locked ? f(l, c) : [];
  });
  if (commands.length) await run({ type: 'batch', label, commands });
}

const layers = (): { l: SceneLayer; c: ClipState }[] =>
  selectedClips().flatMap((c) => {
    const l = layerOf(c);
    return l && !l.locked ? [{ l, c }] : [];
  });

/** Moves to an edge or the centre: -1 left/top, 0 centre, 1 right/bottom, `null` keeps. */
export const alignTo = (x: -1 | 0 | 1 | null, y: -1 | 0 | 1 | null): Promise<void> =>
  each(t('Align'), (l, c) => {
    const b = boundsOf([l]);
    const go = (dir: -1 | 0 | 1 | null, center: number, half: number, size: number): number =>
      dir === null ? center : dir === 0 ? size / 2 : dir < 0 ? half : size - half;
    const cx = go(x, l.cx, (b.x1 - b.x0) / 2, canvasW());
    const cy = go(y, l.cy, (b.y1 - b.y0) / 2, canvasH());
    return [animCommand(c, POS, toPosition(cx, cy), localTime(c))];
  });

/** Aligns the selected pictures with each other. */
export async function alignTogether(x: -1 | 0 | 1 | null, y: -1 | 0 | 1 | null): Promise<void> {
  const all = layers();
  if (all.length < 2) return;
  const o = boundsOf(all.map((e) => e.l));
  await each(t('Align'), (l, c) => {
    const b = boundsOf([l]);
    const go = (dir: -1 | 0 | 1 | null, center: number, from: number, to: number, a: number, z: number): number =>
      dir === null ? center : dir === 0 ? (from + to) / 2 : dir < 0 ? from + (center - a) : to - (z - center);
    return [
      animCommand(
        c,
        POS,
        toPosition(go(x, l.cx, o.x0, o.x1, b.x0, b.x1), go(y, l.cy, o.y0, o.y1, b.y0, b.y1)),
        localTime(c),
      ),
    ];
  });
}

/** Even gaps between three or more pictures; the outer two stay. */
export async function distribute(axis: 'x' | 'y'): Promise<void> {
  const all = layers()
    .map(({ l, c }) => {
      const b = boundsOf([l]);
      return axis === 'x' ? { l, c, a: b.x0, z: b.x1 } : { l, c, a: b.y0, z: b.y1 };
    })
    .sort((p, q) => p.a + p.z - q.a - q.z);
  const first = all[0];
  const last = all[all.length - 1];
  if (!first || !last || all.length < 3) return;
  const gap = (last.z - first.a - all.reduce((s, e) => s + e.z - e.a, 0)) / (all.length - 1);
  let at = first.a;
  const commands = all.map(({ l, c, a, z }) => {
    const by = at - a;
    at += z - a + gap;
    return animCommand(
      c,
      POS,
      toPosition(l.cx + (axis === 'x' ? by : 0), l.cy + (axis === 'y' ? by : 0)),
      localTime(c),
    );
  });
  await run({ type: 'batch', label: t('Distribute'), commands });
}

/** Gives all selected pictures the width or height of the first one. */
export async function matchSize(side: 'w' | 'h'): Promise<void> {
  const all = layers();
  const want = all[0]?.l[side];
  if (!want || all.length < 2) return;
  await each(t('Match size'), (l, c) => {
    const s = shownV(c, SCALE);
    const k = want / Math.max(1e-3, l[side]);
    return [animCommand(c, SCALE, { x: s.x * k, y: s.y * k }, localTime(c))];
  });
}

/** Scales the whole picture into the canvas (`fit`) or over all of it (`fill`), centred. */
export const fitCanvas = (mode: 'fit' | 'fill'): Promise<void> =>
  each(mode === 'fit' ? t('Fit') : t('Fill'), (l, c) => {
    const kx = canvasW() / Math.max(1e-3, l.bw);
    const ky = canvasH() / Math.max(1e-3, l.bh);
    const k = mode === 'fit' ? Math.min(kx, ky) : Math.max(kx, ky);
    const s = shownV(c, SCALE);
    const t = localTime(c);
    return [
      animCommand(c, SCALE, { x: k * (Math.sign(s.x) || 1), y: k * (Math.sign(s.y) || 1) }, t),
      animCommand(c, POS, { x: 0, y: 0 }, t),
    ];
  });

/** Back to the middle, straight, at natural size; keyframes of these go too. */
export const resetTransform = (): Promise<void> =>
  each(t('Reset transform'), (_, c) => {
    const k = c.kind.type === 'sticker' ? 0.6 : 1;
    const base = (value: unknown): unknown => ({ base: value, keyframes: [] });
    return [
      {
        type: 'setClipProps',
        id: c.id,
        patch: {
          kind: {
            visual: {
              position: base({ x: 0, y: c.kind.type === 'caption' ? 0.75 : 0 }),
              scale: base({ x: k, y: k }),
              rotation: base(0),
              uniformScale: true,
              flipH: false,
              flipV: false,
              rotate90: 0,
            },
          },
        },
      },
    ];
  });

export const flipVertical = (): Promise<void> =>
  each(t('Flip vertically'), (_, c) => [
    { type: 'setClipProps', id: c.id, patch: { kind: { visual: { flipV: !visualOf(c)?.flipV } } } },
  ]);

const overlaps = (a: ClipState, b: ClipState): boolean =>
  a.start < b.start + b.duration && b.start < a.start + a.duration;

/**
 * Moves a picture past the next one above or below it at its time (or to the
 * very top/bottom): empty tracks in between do not count as steps.
 */
export async function reorder(dir: 'forward' | 'backward' | 'front' | 'back'): Promise<void> {
  const c = selectedClips()[0];
  if (!c || !visualOf(c)) return;
  const order = project.trackOrder;
  const at = order.indexOf(c.trackId);
  const up = dir === 'forward' || dir === 'front';
  const busy = (i: number): boolean => {
    const t = project.tracks[order[i] ?? ''];
    return !!t && t.kind !== 'audio' && clipsOf(t.id).some((o) => o.id !== c.id && overlaps(o, c));
  };
  let past = -1;
  for (let i = at + (up ? -1 : 1); i >= 0 && i < order.length; i += up ? -1 : 1) {
    if (project.tracks[order[i] ?? '']?.isMain && !up) break;
    if (!busy(i)) continue;
    past = i;
    if (dir === 'forward' || dir === 'backward') break;
  }
  const id = order[past];
  if (!id) return;
  const track: TrackTarget = up ? { type: 'newAbove', id } : { type: 'newBelow', id };
  await run({ type: 'moveClips', ids: [c.id], delta: 0, track });
}
