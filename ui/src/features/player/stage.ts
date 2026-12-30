// What the parts of the player share: the view, coordinates, gesture state.
import { createSignal } from 'solid-js';
import type { Vec2 } from '../../core/ipc/model';
import { canvasW, layerOf, type SceneLayer } from '../../core/scene';
import { playhead } from '../../core/store/playback';
import { project } from '../../core/store/project';
import { ui } from '../../core/store/ui';
import type { GuideLine } from './guides';

/** Stage size and the canvas rectangle inside it, CSS pixels. */
export interface View {
  w: number;
  h: number;
  rx: number;
  ry: number;
  rw: number;
  rh: number;
}

export interface StageCtx {
  host: () => HTMLElement;
  view: () => View;
}

/** Screen pixels per canvas pixel. */
export const zoomOf = (v: View): number => v.rw / Math.max(1, canvasW());

/** Pointer → canvas pixels. */
export function toCanvas(ctx: StageCtx, e: { clientX: number; clientY: number }): Vec2 {
  const r = ctx.host().getBoundingClientRect();
  const v = ctx.view();
  const k = Math.max(1e-6, zoomOf(v));
  return { x: (e.clientX - r.left - v.rx) / k, y: (e.clientY - r.top - v.ry) / k };
}

/** Canvas pixels → stage pixels. */
export function toStage(v: View, p: Vec2): Vec2 {
  const k = zoomOf(v);
  return { x: v.rx + p.x * k, y: v.ry + p.y * k };
}

export interface Hud {
  x: number;
  y: number;
  text: string;
}

const [guides, setGuides] = createSignal<GuideLine[]>([]);
const [hud, setHud] = createSignal<Hud | null>(null);
/** Boxes of pictures that are not in the project yet (a copy or a new item being dragged). */
const [ghosts, setGhosts] = createSignal<SceneLayer[] | null>(null);
export { ghosts, guides, hud, setGhosts, setGuides, setHud };

export function clearGesture(): void {
  setGuides([]);
  setHud(null);
  setGhosts(null);
}

/** Selected pictures on the canvas; at the very end of a clip its box stays. */
export function selectedLayers(): SceneLayer[] {
  if (ui.multicamView || ui.sourcePreviewId) return [];
  const t = playhead();
  return ui.selection.flatMap((id) => {
    const c = project.clips[id];
    if (!c || t < c.start || t > c.start + c.duration || project.tracks[c.trackId]?.hidden) return [];
    const l = layerOf(c);
    return l ? [l] : [];
  });
}
