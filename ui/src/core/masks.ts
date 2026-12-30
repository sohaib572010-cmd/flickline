// The masks of a clip: `kind.mask` first, further ones in `kind.moreMasks`.
import { createSignal } from 'solid-js';
import type { Clip, Mask, MaskShape } from './ipc/model';

const [picked, setPicked] = createSignal(0);
const [pen, setPen] = createSignal<string | null>(null);
/** Id of the clip whose outline is being drawn on the canvas. */
export { pen, setPen };

export const masksOf = (c: Clip | undefined): Mask[] => {
  const k = c?.kind;
  if (!k || !('mask' in k) || !k.mask) return [];
  return k.type === 'media' ? [k.mask, ...(k.moreMasks ?? [])] : [k.mask];
};
/** Which mask of the selected clip is being edited. */
export const maskIndex = (c: Clip | undefined): number => Math.min(picked(), Math.max(0, masksOf(c).length - 1));
export const pickMask = setPicked;
export const maskPath = (i: number): string => (i ? `kind.moreMasks.${i - 1}` : 'kind.mask');

/** Properties of the clip that hold `list`. */
export const maskProps = (c: Clip, list: Mask[]): Record<string, unknown> =>
  c.kind.type === 'media'
    ? { 'kind.mask': list[0] ?? null, 'kind.moreMasks': list.slice(1) }
    : { 'kind.mask': list[0] ?? null };

export function newMask(shape: MaskShape): Mask {
  const n = (base: number): Mask['rotation'] => ({ base });
  const size = shape === 'path' ? 1 : 0.5;
  return {
    shape,
    center: { base: { x: 0, y: 0 } },
    size: { base: { x: size, y: size } },
    rotation: n(0),
    feather: n(0),
    roundness: n(0),
    invert: false,
  };
}
