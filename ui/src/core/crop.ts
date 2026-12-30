// Cropping on the canvas: which clip is being cropped, and the arithmetic.
// Rectangles are fractions of the source picture.
import { createSignal } from 'solid-js';
import type { Crop, Rect } from './ipc/model';
import { getPath } from './path';
import { pause } from './actions';
import { project } from './store/project';
import { playhead, playing } from './store/playback';
import { toast, ui } from './store/ui';
import { t } from './i18n';
import { clamp } from './util';

const [cropping, setCropping] = createSignal<string | null>(null);
/** The clip whose crop handles are on the canvas. */
export { cropping };
export const endCrop = (): void => void setCropping(null);

/** Shows the crop handles for the selected clip. */
export function startCrop(): void {
  const c = project.clips[ui.selection[0] ?? ''];
  if (!c || (c.kind.type !== 'media' && c.kind.type !== 'sticker') || !getPath(c, 'kind.visual.crop')) {
    toast(t('Select a video, picture or sticker to crop'));
    return;
  }
  if (project.tracks[c.trackId]?.locked) {
    toast(t('The track is locked'), 'error');
    return;
  }
  if (playhead() < c.start || playhead() >= c.start + c.duration) {
    toast(t('Move the playhead over the clip to crop it'));
    return;
  }
  if (playing()) pause();
  setCropping(c.id);
}

export const FULL: Crop = { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 };

export const CROP_RATIOS: { id: string | null; label: string; value: number | null }[] = [
  { id: null, label: t('Free'), value: null },
  { id: '16:9', label: '16:9', value: 16 / 9 },
  { id: '9:16', label: '9:16', value: 9 / 16 },
  { id: '1:1', label: '1:1', value: 1 },
  { id: '4:3', label: '4:3', value: 4 / 3 },
  { id: '3:4', label: '3:4', value: 3 / 4 },
  { id: '2.35:1', label: '2.35:1', value: 2.35 },
];

const MIN = 0.05;

/**
 * Largest rect with pixel aspect `ratio` centred on `r` that fits in the unit
 * square. `srcAspect` is the source width/height, since `r` is normalized.
 */
export function fitRatio(r: Rect, ratio: number, srcAspect: number): Rect {
  const k = ratio / srcAspect; // required normalized w/h
  let w = r.w;
  let h = w / k;
  if (h > r.h) {
    h = r.h;
    w = h * k;
  }
  if (w > 1) {
    w = 1;
    h = w / k;
  }
  if (h > 1) {
    h = 1;
    w = h * k;
  }
  const cx = r.x + r.w / 2;
  const cy = r.y + r.h / 2;
  return { x: clamp(cx - w / 2, 0, 1 - w), y: clamp(cy - h / 2, 0, 1 - h), w, h };
}

export type CropHandle = 'move' | 'nw' | 'ne' | 'sw' | 'se' | 'n' | 's' | 'e' | 'w';

/**
 * Applies a drag of (`dx`, `dy`) (normalized units) on `handle` to `r0`,
 * clamped to the unit square, honouring a locked pixel aspect when given.
 */
export function dragRect(
  r0: Rect,
  handle: CropHandle,
  dx: number,
  dy: number,
  ratio: number | null,
  srcAspect: number,
): Rect {
  if (handle === 'move') return { ...r0, x: clamp(r0.x + dx, 0, 1 - r0.w), y: clamp(r0.y + dy, 0, 1 - r0.h) };
  if (handle.length === 1) {
    // One edge; with a fixed ratio the other side grows around its middle.
    const across = handle === 'e' || handle === 'w';
    const grow = handle === 'e' ? dx : handle === 'w' ? -dx : handle === 's' ? dy : -dy;
    const first = handle === 'w' || handle === 'n';
    const [p0, s0] = across ? [r0.x, r0.w] : [r0.y, r0.h];
    const room = first ? p0 + s0 : 1 - p0;
    let size = clamp(s0 + grow, MIN, room);
    let [q, other] = across ? [r0.y, r0.h] : [r0.x, r0.w];
    if (ratio !== null) {
      const k = across ? srcAspect / ratio : ratio / srcAspect;
      const want = Math.min(1, size * k);
      size = want / k;
      q = clamp(q + (other - want) / 2, 0, 1 - want);
      other = want;
    }
    const p = first ? p0 + s0 - size : p0;
    return across ? { x: p, y: q, w: size, h: other } : { x: q, y: p, w: other, h: size };
  }
  const west = handle === 'nw' || handle === 'sw';
  const north = handle === 'nw' || handle === 'ne';
  // Opposite (fixed) corner.
  const fx = west ? r0.x + r0.w : r0.x;
  const fy = north ? r0.y + r0.h : r0.y;
  let mx = clamp((west ? r0.x : r0.x + r0.w) + dx, 0, 1);
  let my = clamp((north ? r0.y : r0.y + r0.h) + dy, 0, 1);
  let w = Math.max(MIN, Math.abs(mx - fx));
  let h = Math.max(MIN, Math.abs(my - fy));
  if (ratio !== null) {
    const k = ratio / srcAspect;
    if (w / h > k) w = h * k;
    else h = w / k;
    // Keep inside the frame from the fixed corner.
    const maxW = west ? fx : 1 - fx;
    const maxH = north ? fy : 1 - fy;
    if (w > maxW) {
      w = maxW;
      h = w / k;
    }
    if (h > maxH) {
      h = maxH;
      w = h * k;
    }
  }
  mx = west ? fx - w : fx + w;
  my = north ? fy - h : fy + h;
  return { x: Math.min(fx, mx), y: Math.min(fy, my), w, h };
}
