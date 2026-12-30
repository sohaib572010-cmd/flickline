// Pan and zoom over a whole clip ("Ken Burns"), written as ordinary keyframes.
import type { Clip, Command, Vec2 } from './ipc/model';
import { run } from './actions';
import { patchAll } from './path';
import { t } from './i18n';
import { uuidv7 } from './util';

export type PanZoom = 'none' | 'in' | 'out' | 'left' | 'right' | 'up' | 'down';
export const PAN_ZOOMS: { id: PanZoom; label: string }[] = [
  { id: 'none', label: t('None') },
  { id: 'in', label: t('Zoom in') },
  { id: 'out', label: t('Zoom out') },
  { id: 'left', label: t('Move left') },
  { id: 'right', label: t('Move right') },
  { id: 'up', label: t('Move up') },
  { id: 'down', label: t('Move down') },
];

/**
 * Keyframes from the first to the last moment of the clip. `fit`: the share of
 * the canvas the picture covers at scale 1.
 */
export function panZoomProps(
  c: Clip,
  move: PanZoom,
  amount: number,
  fit: { w: number; h: number },
): Record<string, unknown> {
  if (!('visual' in c.kind)) return {};
  const v = c.kind.visual;
  const pos = v.position.base;
  const own = v.scale.base;
  const path = 'kind.visual';
  if (move === 'none') return { [`${path}.position.keyframes`]: [], [`${path}.scale.keyframes`]: [] };
  // A picture nobody placed yet is made to fill the canvas, so that no edge shows.
  const untouched = own.x === 1 && own.y === 1 && !pos.x && !pos.y;
  const k = untouched ? 1 / Math.max(0.01, Math.min(fit.w, fit.h)) : 1;
  const small = { x: own.x * k, y: own.y * k };
  const big = { x: small.x * (1 + amount), y: small.y * (1 + amount) };
  // How far the enlarged picture can go before its edge appears.
  const room = { x: Math.max(0, small.x * fit.w) * amount, y: Math.max(0, small.y * fit.h) * amount };
  const [dx, dy] = { left: [-1, 0], right: [1, 0], up: [0, -1], down: [0, 1], in: [0, 0], out: [0, 0] }[move] as [
    number,
    number,
  ];
  const keys = (a: Vec2, b: Vec2): unknown[] => {
    const interp = { type: 'ease', preset: 'easeInOut' };
    return [
      { id: uuidv7(), t: 0, value: a, interp },
      { id: uuidv7(), t: c.duration, value: b, interp },
    ];
  };
  const at = (s: number): Vec2 => ({ x: pos.x + dx * s * room.x, y: pos.y + dy * s * room.y });
  return {
    [`${path}.scale.keyframes`]: move === 'in' ? keys(small, big) : move === 'out' ? keys(big, small) : keys(big, big),
    [`${path}.position.keyframes`]: dx || dy ? keys(at(-1), at(1)) : [],
  };
}

export async function panZoom(
  clips: Clip[],
  move: PanZoom,
  amount: number,
  fit: (c: Clip) => { w: number; h: number },
): Promise<void> {
  const commands = clips.map((c): Command => ({
    type: 'setClipProps',
    id: c.id,
    patch: patchAll(panZoomProps(c, move, amount, fit(c))),
  }));
  if (commands.length) await run({ type: 'batch', label: t('Pan and zoom'), commands }, true);
}
