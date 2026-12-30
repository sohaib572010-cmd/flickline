// What is on the canvas at a moment, computed here so that hovering, clicking
// and dragging never wait for the backend. Sizes that only the engine knows
// (texts, stickers) are fetched once per content and remembered.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import type { Clip, Crop, TextSource, TextStyle, Vec2, VisualProps } from './ipc/model';
import { liveObject, liveValue } from './live';
import { directionV, localTime, shownF, shownV } from './props';
import { project, type ClipState } from './store/project';
import { contentOf, isTextClip, spansOf, styleOf } from './textSession';
import type { TextLayout } from './textLayout';

/** A picture on the canvas; canvas pixels, `rot` in degrees. */
export interface SceneLayer {
  clip: ClipState;
  cx: number;
  cy: number;
  /** Drawn size, always positive. */
  w: number;
  h: number;
  rot: number;
  /** Size at scale 1. */
  bw: number;
  bh: number;
  locked: boolean;
}

export const canvasW = (): number => project.settings?.canvas.width ?? 1920;
export const canvasH = (): number => project.settings?.canvas.height ?? 1080;
export const canvasShort = (): number => Math.min(canvasW(), canvasH());

export const fitSize = (w: number, h: number, dw: number, dh: number): [number, number] => {
  const k = Math.min(dw / Math.max(1e-4, w), dh / Math.max(1e-4, h));
  return [w * k, h * k];
};

/** Fits a picture after crop and quarter turns (`cl_model::eval::fit_base_size`). */
export function fitBase(
  sw: number,
  sh: number,
  crop: Pick<Crop, 'rect'>,
  rotate90: number,
  dw: number,
  dh: number,
): [number, number] {
  const w = sw * Math.max(1e-4, crop.rect.w);
  const h = sh * Math.max(1e-4, crop.rect.h);
  return rotate90 % 2 === 1 ? fitSize(h, w, dw, dh) : fitSize(w, h, dw, dh);
}

export function visualOf(c: Clip | undefined): VisualProps | null {
  const k = c?.kind;
  return k && 'visual' in k ? k.visual : null;
}

// ---------------------------------------------------------------- texts

const [sizes, bumpSizes] = createSignal(0);
const layouts = new Map<string, TextLayout>();
/** Last known layout of each clip: shown until the next one arrives. */
const lastLayout = new Map<string, { text: string; layout: TextLayout }>();
const wanted = new Map<string, { key: string; source: TextSource; w: number; h: number }>();
const running = new Set<string>();

/** Only what moves letters: colours, shadows and the like do not. */
function layoutKey(content: string, st: TextStyle, spans: unknown, bubble: unknown): string {
  return JSON.stringify([
    canvasW(),
    canvasH(),
    content,
    [st.fontFamily, st.fontSize, st.bold, st.italic, st.case, st.letterSpacing, st.lineSpacing, st.align, st.valign],
    [st.wrapWidth, st.boxHeight, st.direction, st.orientation, st.curve],
    [st.stroke.enabled && st.stroke.width, st.stroke2.enabled && st.stroke2.width],
    spans,
    bubble,
  ]);
}

function fetchLayout(id: string): void {
  const next = wanted.get(id);
  if (!next || running.has(id)) return;
  wanted.delete(id);
  running.add(id);
  void api()
    .textLayout(next.source, next.w, next.h)
    .then((layout) => {
      if (layouts.size > 512) layouts.clear();
      layouts.set(next.key, layout);
      lastLayout.set(id, { text: next.source.content, layout });
      bumpSizes((n) => n + 1);
    })
    .catch(() => undefined)
    .finally(() => {
      running.delete(id);
      fetchLayout(id);
    });
}

/**
 * Layout of a text clip as shown now. While a new one is on its way the last
 * one is returned, together with the text it belongs to.
 */
export function layoutOf(c: Clip): { text: string; layout: TextLayout } | null {
  sizes();
  if (!isTextClip(c)) return null;
  const content = contentOf(c);
  let style = styleOf(c);
  if (c.kind.type === 'caption' && style.wrapWidth === null) style = { ...style, wrapWidth: 0.9 };
  const spans = spansOf(c);
  const bubble = c.kind.type === 'text' ? c.kind.bubble : null;
  const key = layoutKey(content, style, spans, bubble);
  const hit = layouts.get(key);
  if (hit) {
    const l = { text: content, layout: hit };
    lastLayout.set(c.id, l);
    return l;
  }
  const source: TextSource = {
    content,
    style,
    spans,
    anim: REST,
    bubble,
    bubbleStyle: c.kind.type === 'text' ? c.kind.bubbleStyle : BUBBLE,
    highlight: null,
  };
  wanted.set(c.id, { key, source, w: canvasW(), h: canvasH() });
  fetchLayout(c.id);
  return lastLayout.get(c.id) ?? null;
}

/** Forgets measured texts (fonts were added or removed). */
export function forgetLayouts(): void {
  layouts.clear();
  bumpSizes((n) => n + 1);
}

const REST: TextSource['anim'] = {
  opacity: 1,
  scale: { x: 1, y: 1 },
  offset: { x: 0, y: 0 },
  rotation: 0,
  blur: 0,
  reveal: 1,
  glyph: 'none',
  phase: 0,
};
const BUBBLE = {
  fill: { r: 0.07, g: 0.07, b: 0.09, a: 0.92 },
  stroke: { r: 1, g: 1, b: 1, a: 1 },
  strokeWidth: 4,
  padding: 28,
};
export { BUBBLE as DEFAULT_BUBBLE };

// ---------------------------------------------------------------- stickers

const stickers = new Map<string, [number, number] | null>();
function stickerSize(id: string): [number, number] {
  sizes();
  const known = stickers.get(id);
  if (known) return known;
  if (!stickers.has(id)) {
    stickers.set(id, null);
    void api()
      .stickerSize(id)
      .then((s) => {
        if (!s) return;
        stickers.set(id, s);
        bumpSizes((n) => n + 1);
      })
      .catch(() => stickers.delete(id));
  }
  return [1, 1];
}

// ---------------------------------------------------------------- layers

/** Size of a clip's picture at scale 1, canvas pixels. */
export function baseSize(c: Clip): [number, number] {
  const cw = canvasW();
  const ch = canvasH();
  const k = c.kind;
  if (k.type === 'text' || k.type === 'caption') {
    const l = layoutOf(c)?.layout;
    const px = k.style.fontSize * (canvasShort() / 1080);
    const [w, h] = l ? [l.width, l.height] : [px * 4, px * k.style.lineSpacing];
    return k.visual.rotate90 % 2 === 1 ? [h, w] : [w, h];
  }
  if (k.type === 'media' || k.type === 'sticker') {
    const crop = liveObject<Crop>(c, 'kind.visual.crop');
    const m = k.media ? project.media[k.media] : undefined;
    let size: [number, number];
    if (m) {
      const turned = Math.round((m.info.rotation || 0) / 90) % 2 !== 0;
      size = [m.info.width || 16, m.info.height || 9];
      if (turned) size.reverse();
    } else size = k.type === 'sticker' ? stickerSize(k.stickerId) : [16, 9];
    if (k.type === 'media') return fitBase(size[0], size[1], crop, k.visual.rotate90, cw, ch);
    const short = canvasShort() * 0.4;
    return fitBase(size[0], size[1], crop, k.visual.rotate90, short, short);
  }
  if (k.type === 'shape' && k.shape !== 'background') {
    // `cl_model::eval`: reference pixels plus the outline around them.
    const size = liveObject<Vec2>(c, 'kind.size');
    const border = k.stroke.enabled ? (liveValue<number>(c, 'kind.stroke.width') ?? 0) * 2 : 0;
    const px = canvasShort() / 1080;
    const [w, h] = [(size.x + border) * px, (size.y + border) * px];
    return k.visual.rotate90 % 2 === 1 ? [h, w] : [w, h];
  }
  return [cw, ch];
}

/** Degrees that `orientToPath` adds. */
export function pathAngle(c: Clip): number {
  const v = visualOf(c);
  if (!v?.orientToPath) return 0;
  const d = directionV(v.position, localTime(c));
  return d.x || d.y ? (Math.atan2(d.y * canvasH(), d.x * canvasW()) * 180) / Math.PI : 0;
}

/** Placement of a clip's picture at the playhead, gestures included. */
export function layerOf(c: ClipState): SceneLayer | null {
  if (!visualOf(c)) return null;
  const pos = shownV(c, 'kind.visual.position');
  const scale = shownV(c, 'kind.visual.scale');
  const [bw, bh] = baseSize(c);
  return {
    clip: c,
    cx: canvasW() * 0.5 * (1 + pos.x),
    cy: canvasH() * 0.5 * (1 + pos.y),
    w: bw * Math.abs(scale.x),
    h: bh * Math.abs(scale.y),
    rot: shownF(c, 'kind.visual.rotation') + pathAngle(c),
    bw,
    bh,
    locked: !!project.tracks[c.trackId]?.locked,
  };
}

/** Visible pictures at `t`, the top one first. */
export function sceneAt(t: number): SceneLayer[] {
  const out: SceneLayer[] = [];
  for (const tid of project.trackOrder) {
    const track = project.tracks[tid];
    if (!track || track.hidden || track.kind === 'audio') continue;
    for (const id of track.clipIds) {
      const c = project.clips[id];
      if (!c || !c.enabled || t < c.start || t >= c.start + c.duration) continue;
      const l = layerOf(c);
      if (l) out.push(l);
    }
  }
  return out;
}

export const rotate = (x: number, y: number, deg: number): Vec2 => {
  const a = (deg * Math.PI) / 180;
  const s = Math.sin(a);
  const c = Math.cos(a);
  return { x: x * c - y * s, y: x * s + y * c };
};

/** Canvas point → the layer's own axes (origin at its centre, drawn size). */
export const toLocal = (l: Pick<SceneLayer, 'cx' | 'cy' | 'rot'>, p: Vec2): Vec2 =>
  rotate(p.x - l.cx, p.y - l.cy, -l.rot);

/** Layers under a point, the top one first. `tol`: canvas pixels around them. */
export function hitLayers(scene: readonly SceneLayer[], p: Vec2, tol: number): SceneLayer[] {
  return scene.filter((l) => {
    if (l.locked) return false;
    const q = toLocal(l, p);
    // Tiny layers get a margin to grab them by.
    const m = (size: number): number => Math.max(0, tol - size / 2) + size / 2;
    return Math.abs(q.x) <= m(l.w) && Math.abs(q.y) <= m(l.h);
  });
}

export function cornersOf(l: Pick<SceneLayer, 'cx' | 'cy' | 'w' | 'h' | 'rot'>): Vec2[] {
  return (
    [
      [-1, -1],
      [1, -1],
      [1, 1],
      [-1, 1],
    ] as const
  ).map(([sx, sy]) => {
    const p = rotate((sx * l.w) / 2, (sy * l.h) / 2, l.rot);
    return { x: l.cx + p.x, y: l.cy + p.y };
  });
}

export interface Bounds {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

export function boundsOf(layers: readonly Pick<SceneLayer, 'cx' | 'cy' | 'w' | 'h' | 'rot'>[]): Bounds {
  const pts = layers.flatMap(cornersOf);
  return {
    x0: Math.min(...pts.map((p) => p.x)),
    y0: Math.min(...pts.map((p) => p.y)),
    x1: Math.max(...pts.map((p) => p.x)),
    y1: Math.max(...pts.map((p) => p.y)),
  };
}

// ---------------------------------------------------------------- text on the canvas

/** Straight text coordinates of a canvas point, through turns, flips and curve. */
export function toText(l: SceneLayer, scale: Vec2, p: Vec2, unwarp: (x: number, y: number) => Vec2): Vec2 {
  const vis = visualOf(l.clip);
  const q = toLocal(l, p);
  let x = q.x / (scale.x || 1);
  let y = q.y / (scale.y || 1);
  for (let i = 0; i < (vis?.rotate90 ?? 0) % 4; i++) [x, y] = [y, -x];
  if (vis?.flipH) x = -x;
  if (vis?.flipV) y = -y;
  return unwarp(x, y);
}

/** Bent text coordinates → canvas. */
export function fromText(l: SceneLayer, scale: Vec2, p: Vec2): Vec2 {
  const vis = visualOf(l.clip);
  let x = vis?.flipH ? -p.x : p.x;
  let y = vis?.flipV ? -p.y : p.y;
  for (let i = 0; i < (vis?.rotate90 ?? 0) % 4; i++) [x, y] = [-y, x];
  const q = rotate(x * scale.x, y * scale.y, l.rot);
  return { x: l.cx + q.x, y: l.cy + q.y };
}
