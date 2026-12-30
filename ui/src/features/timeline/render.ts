// Canvas2D timeline painters (ADR-0008). Three layers: background (lanes,
// ruler), content (clips) and overlay (playhead, skimmer, guides, ghosts).
import type { ClipState, TrackState } from '../../core/store/project';
import { FLICKS_PER_SECOND, formatRuler, formatTimecode } from '../../core/time';
import type { Marker } from '../../core/ipc/model';
import { evalF, type AnimF } from '../../core/props';
import { sourceTimeAt } from '../../core/speed';
import {
  HEADER_W,
  LANE_H,
  RULER_H,
  rowH,
  rulerStep,
  timeToX,
  visibleRange,
  volumeLineY,
  type LayoutTrack,
} from './geometry';
import type { Strip } from './media';
import type { Shown } from './shown';
import { t } from '../../core/i18n';
import type { Fx } from './view';

export interface View {
  w: number;
  h: number;
  pxPerSec: number;
  scrollX: number;
  dpr: number;
}

/** Theme-dependent chrome colors, read from CSS tokens (styles/tokens.css). */
export const tlTheme = {
  lane: '#19191c',
  mainLane: '#1b1b1f',
  ruler: '#141417',
  tick: 'rgba(255,255,255,0.22)',
  label: '#8d8d96',
  header: '#141417',
  accent: '#00c8d4',
  accentSoft: 'rgba(0,200,212,0.12)',
  accentLine: 'rgba(0,200,212,0.7)',
  accentInk: '#032024',
  playhead: '#f2f2f4',
};

/** Re-reads timeline colors from the active theme; call after a theme switch. */
export function refreshTimelineTheme(): void {
  if (typeof document === 'undefined') return;
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string, fb: string): string => cs.getPropertyValue(name).trim() || fb;
  const rgb = v('--accent-rgb', '0 200 212');
  tlTheme.lane = v('--tl-track', tlTheme.lane);
  tlTheme.mainLane = v('--tl-track-alt', tlTheme.mainLane);
  tlTheme.ruler = v('--tl-ruler', tlTheme.ruler);
  tlTheme.header = v('--tl-bg', tlTheme.header);
  tlTheme.tick = v('--tl-tick', tlTheme.tick);
  tlTheme.label = v('--tl-label', tlTheme.label);
  tlTheme.accent = v('--accent', tlTheme.accent);
  tlTheme.accentInk = v('--accent-ink', tlTheme.accentInk);
  tlTheme.accentSoft = `rgb(${rgb} / 0.12)`;
  tlTheme.accentLine = `rgb(${rgb} / 0.7)`;
  tlTheme.playhead = v('--tl-playhead', tlTheme.playhead);
  rulerAtlas = null;
}

const COLORS: Record<string, [string, string]> = {
  media: ['#1f6a70', '#2a8b92'],
  audio: ['#1d4f8f', '#2763ad'],
  text: ['#a6513e', '#bd6550'],
  sticker: ['#b9822a', '#cf9435'],
  shape: ['#a5762a', '#bb8838'],
  effect: ['#6f55b5', '#8268c9'],
  filter: ['#23826f', '#2c9a84'],
  adjustment: ['#4f5b6b', '#5f6c7e'],
  caption: ['#8a4f9e', '#9d61b2'],
  compound: ['#3a5f8a', '#4a73a3'],
};

export function setupCanvas(c: HTMLCanvasElement, v: View): CanvasRenderingContext2D | null {
  const w = Math.round(v.w * v.dpr);
  const h = Math.round(v.h * v.dpr);
  if (c.width !== w || c.height !== h) {
    c.width = w;
    c.height = h;
    c.style.width = `${v.w}px`;
    c.style.height = `${v.h}px`;
  }
  const ctx = c.getContext('2d');
  if (!ctx) return null;
  ctx.setTransform(v.dpr, 0, 0, v.dpr, 0, 0);
  ctx.clearRect(0, 0, v.w, v.h);
  return ctx;
}

const RULER_CHARS = '|0123456789:';
interface GlyphAtlas {
  dpr: number;
  canvas: OffscreenCanvas | HTMLCanvasElement;
  h: number;
  glyphs: Record<string, { x: number; w: number }>;
}
let rulerAtlas: GlyphAtlas | null = null;

function getRulerAtlas(dpr: number): GlyphAtlas | null {
  if (rulerAtlas && rulerAtlas.dpr === dpr) return rulerAtlas;
  const scratch = makeCanvas(4, 4);
  const sctx = scratch.getContext('2d');
  if (!sctx) return null;
  sctx.font = '10.5px Inter, sans-serif';
  const glyphs: Record<string, { x: number; w: number }> = {};
  let totalW = 0;
  for (const ch of RULER_CHARS) {
    const w = Math.max(1, Math.ceil(sctx.measureText(ch).width));
    glyphs[ch] = { x: totalW, w };
    totalW += w + 1;
  }
  const h = 16;
  const canvas = makeCanvas(Math.ceil(totalW * dpr), Math.ceil(h * dpr));
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.scale(dpr, dpr);
  ctx.font = '10.5px Inter, sans-serif';
  ctx.fillStyle = tlTheme.label;
  ctx.textBaseline = 'middle';
  for (const ch of RULER_CHARS) {
    const g = glyphs[ch];
    if (g) ctx.fillText(ch, g.x, h / 2);
  }
  rulerAtlas = { dpr, canvas, h, glyphs };
  return rulerAtlas;
}

function drawRulerText(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, dpr: number): void {
  const atlas = getRulerAtlas(dpr);
  if (!atlas) {
    ctx.font = '10.5px Inter, sans-serif';
    ctx.textBaseline = 'middle';
    ctx.fillStyle = tlTheme.label;
    ctx.fillText(text, x, y);
    return;
  }
  const top = y - atlas.h / 2;
  const sh = Math.ceil(atlas.h * dpr);
  let dx = x;
  for (let i = 0; i < text.length; i++) {
    const g = atlas.glyphs[text[i] ?? ''];
    if (!g) {
      dx += 4;
      continue;
    }
    ctx.drawImage(atlas.canvas, g.x * dpr, 0, g.w * dpr, sh, dx, top, g.w, atlas.h);
    dx += g.w;
  }
}

interface LabelSprite {
  canvas: OffscreenCanvas | HTMLCanvasElement;
  w: number;
  h: number;
}
const MAX_LABEL_SPRITES = 512;
const labelSprites = new Map<string, LabelSprite>();
let labelMeasureCtx: WaveCtx | null = null;

function getLabelSprite(text: string, dpr: number): LabelSprite | null {
  const key = `${dpr}|${text}`;
  const hit = labelSprites.get(key);
  if (hit) {
    labelSprites.delete(key);
    labelSprites.set(key, hit);
    return hit;
  }
  if (!labelMeasureCtx) {
    labelMeasureCtx = makeCanvas(4, 4).getContext('2d');
    if (labelMeasureCtx) labelMeasureCtx.font = '11px Inter, sans-serif';
  }
  if (!labelMeasureCtx) return null;
  const w = Math.max(1, Math.min(600, Math.ceil(labelMeasureCtx.measureText(text).width) + 2));
  const h = 16;
  const canvas = makeCanvas(Math.ceil(w * dpr), Math.ceil(h * dpr));
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.scale(dpr, dpr);
  ctx.font = '11px Inter, sans-serif';
  ctx.fillStyle = '#f2f2f2';
  ctx.textBaseline = 'middle';
  ctx.fillText(text, 0, h / 2);
  const sprite = { canvas, w, h };
  labelSprites.set(key, sprite);
  if (labelSprites.size > MAX_LABEL_SPRITES) {
    const oldest = labelSprites.keys().next().value;
    if (oldest !== undefined) labelSprites.delete(oldest);
  }
  return sprite;
}

function drawClipLabel(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  maxW: number,
  dpr: number,
): void {
  if (maxW <= 4) return;
  const sprite = getLabelSprite(text, dpr);
  if (!sprite) {
    ctx.font = '11px Inter, sans-serif';
    ctx.textBaseline = 'middle';
    ctx.fillStyle = '#f2f2f2';
    ctx.fillText(text, x, y, maxW);
    return;
  }
  const dw = Math.min(sprite.w, maxW);
  if (dw <= 0) return;
  ctx.drawImage(sprite.canvas, 0, 0, dw * dpr, sprite.h * dpr, x, y - sprite.h / 2, dw, sprite.h);
}

export function drawBackground(
  ctx: CanvasRenderingContext2D,
  v: View,
  tracks: LayoutTrack[],
  fps: number,
  markers: readonly Marker[],
  inOut: [number | null, number | null],
  rendered: readonly { start: number; duration: number; fresh: boolean }[] = [],
): void {
  // Lanes (culled to vertical viewport).
  const laneW = v.w - HEADER_W;
  ctx.fillStyle = tlTheme.lane;
  for (const t of tracks) {
    if (t.y + rowH(t) <= RULER_H || t.y >= v.h) continue;
    if (t.isMain) continue;
    ctx.fillRect(HEADER_W, t.y, laneW, rowH(t));
  }
  for (const t of tracks) {
    if (!t.isMain || t.y + rowH(t) <= RULER_H || t.y >= v.h) continue;
    ctx.fillStyle = tlTheme.mainLane;
    ctx.fillRect(HEADER_W, t.y, laneW, rowH(t));
  }
  // Ruler.
  ctx.fillStyle = tlTheme.ruler;
  ctx.fillRect(HEADER_W, 0, laneW, RULER_H);
  const { major, minor } = rulerStep(v.pxPerSec, fps);
  const t0 = Math.max(0, v.scrollX / v.pxPerSec);
  const t1 = t0 + laneW / v.pxPerSec;
  ctx.fillStyle = tlTheme.tick;
  const fpsR = { num: Math.round(fps * 1000), den: 1000 };
  const labels: { text: string; x: number }[] = [];
  const startStep = Math.max(0, Math.floor(t0 / minor));
  const endStep = Math.ceil((t1 + minor) / minor);
  for (let step = startStep; step <= endStep; step++) {
    const s = step * minor;
    const x = Math.round(timeToX(s * FLICKS_PER_SECOND, v.pxPerSec, v.scrollX));
    if (x < HEADER_W) continue;
    if (x > v.w + 1) break;
    const isMajor = Math.abs(s / major - Math.round(s / major)) < 1e-6;
    const th = isMajor ? 10 : 5;
    ctx.fillRect(x, RULER_H - th, 1, th);
    if (isMajor) {
      const label =
        major < 1 ? formatTimecode(s * FLICKS_PER_SECOND, fpsR).slice(3) : formatRuler(s * FLICKS_PER_SECOND);
      labels.push({ text: `|${label}`, x: x - 1 });
    }
  }
  for (const l of labels) drawRulerText(ctx, l.text, l.x, 10, v.dpr);
  // In/out range.
  const [a, b] = inOut;
  if (a !== null || b !== null) {
    const xa = timeToX(a ?? 0, v.pxPerSec, v.scrollX);
    const xb = b !== null ? timeToX(b, v.pxPerSec, v.scrollX) : v.w;
    ctx.fillStyle = tlTheme.accentSoft;
    ctx.fillRect(Math.max(HEADER_W, xa), 0, xb - Math.max(HEADER_W, xa), RULER_H);
    ctx.fillStyle = tlTheme.accent;
    if (a !== null && xa >= HEADER_W) ctx.fillRect(xa, RULER_H - 4, 2, 4);
    if (b !== null) ctx.fillRect(xb - 2, RULER_H - 4, 2, 4);
  }
  // Parts drawn ahead of time.
  for (const r of rendered) {
    const x0 = Math.max(HEADER_W, timeToX(r.start, v.pxPerSec, v.scrollX));
    const x1 = Math.min(v.w, timeToX(r.start + r.duration, v.pxPerSec, v.scrollX));
    if (x1 <= x0) continue;
    ctx.fillStyle = r.fresh ? '#35c26b' : '#e0b030';
    ctx.fillRect(x0, 0, x1 - x0, 2);
  }
  // Markers: a flag, a bar if it covers a stretch, and its name.
  for (const [i, m] of markers.entries()) {
    const x = timeToX(m.time, v.pxPerSec, v.scrollX);
    const len = ((m.duration ?? 0) / FLICKS_PER_SECOND) * v.pxPerSec;
    if (x + len < HEADER_W - 8 || x > v.w) continue;
    ctx.fillStyle = m.color;
    if (len > 0) {
      ctx.globalAlpha = 0.45;
      ctx.fillRect(x, RULER_H - 8, len, 5);
      ctx.globalAlpha = 1;
      ctx.fillRect(x + len - 2, RULER_H - 12, 2, 9);
    }
    ctx.beginPath();
    ctx.moveTo(x, RULER_H - 12);
    ctx.lineTo(x + 7, RULER_H - 12);
    ctx.lineTo(x + 7, RULER_H - 6);
    ctx.lineTo(x, RULER_H - 3);
    ctx.closePath();
    ctx.fill();
    const next = markers[i + 1];
    const room = next ? timeToX(next.time, v.pxPerSec, v.scrollX) - x - 14 : 160;
    if (m.label && room > 20) drawClipLabel(ctx, m.label, x + 10, RULER_H - 8, Math.min(160, room), v.dpr);
  }
  // Header column background.
  ctx.fillStyle = tlTheme.header;
  ctx.fillRect(0, 0, HEADER_W, v.h);
}

/** Everything the clip layer is drawn from. */
export interface Scene {
  view: View;
  rows: readonly LayoutTrack[];
  tracks: Record<string, TrackState>;
  shown: Shown;
  selection: ReadonlySet<string>;
  selectedTransition: string | null;
  fx: Fx;
  fps: { num: number; den: number };
  media: (id: string) => { kind: string; missing: boolean; hasAudio: boolean; length: number | null } | null;
  strip: (id: string) => Strip | null;
  wave: (id: string) => Int8Array | null;
  waveDb: boolean;
  keys: (c: ClipState) => readonly number[];
  /** Open keyframe lanes of a clip. */
  lanes: (c: ClipState) => readonly { label: string; keys: readonly { t: number; on: boolean }[] }[];
  /** The place a clip is drawn at (it may still be gliding there). */
  startOf: (c: ClipState) => number;
  /** Values a gesture elsewhere shows on this clip. */
  look: (c: ClipState) => ClipLook | null;
  /** Frames a linked clip is out of step with its partner. */
  offset: (id: string) => number;
  hoverVolume: string | null;
}

export interface ClipLook {
  volume?: AnimF;
  fadeIn?: number;
  fadeOut?: number;
  text?: string;
}

function kindKey(c: ClipState, trackKind: string): string {
  if (c.kind.type === 'media' && (trackKind === 'audio' || c.kind.audioOnly)) return 'audio';
  return c.kind.type;
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number): void {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, Math.min(r, w / 2, h / 2));
}

/** What a waveform tile shows: both sides together, or one of them. */
type Side = 'both' | 'left' | 'right';

/** Height (0 to 1) of a level given as 0 to 127. */
const waveScale = (v: number, db: boolean): number =>
  db ? (v <= 0 ? 0 : Math.max(0, 1 + (20 * Math.log10(v / 127)) / 45)) : v / 127;

/** Bytes per 256 samples: lowest, highest, RMS of the left, then of the right side. */
const STRIDE = 6;

/** Peaks as a soft shape, loudness (RMS) as a solid one inside it; one bar per px. */
function paintPeaks(
  ctx: WaveCtx,
  peaks: Int8Array,
  w: number,
  h: number,
  srcStart: number,
  srcPerPx: number,
  side: Side,
  db: boolean,
  color: string,
): void {
  const mid = h / 2;
  const k = 48000 / 256 / FLICKS_PER_SECOND;
  const from = side === 'right' ? 3 : 0;
  const to = side === 'left' ? 0 : 3;
  const loud = new Float32Array(w);
  ctx.fillStyle = color;
  ctx.globalAlpha = 0.5;
  ctx.beginPath();
  for (let px = 0; px < w; px++) {
    const s0 = Math.max(0, Math.floor((srcStart + px * srcPerPx) * k));
    const s1 = Math.max(s0 + 1, Math.floor((srcStart + (px + 1) * srcPerPx) * k));
    let mn = 0;
    let mx = 0;
    let sum = 0;
    let n = 0;
    for (let i = s0 * STRIDE; i < s1 * STRIDE && i + STRIDE <= peaks.length; i += STRIDE) {
      for (let c = from; c <= to; c += 3) {
        const lo = peaks[i + c] ?? 0;
        const hi = peaks[i + c + 1] ?? 0;
        const r = peaks[i + c + 2] ?? 0;
        if (lo < mn) mn = lo;
        if (hi > mx) mx = hi;
        sum += r * r;
        n++;
      }
    }
    const a = waveScale(mx, db) * mid;
    const b = waveScale(-mn, db) * mid;
    loud[px] = n ? Math.min(waveScale(Math.sqrt(sum / n), db) * mid, Math.max(a, b)) : 0;
    ctx.rect(px, mid - a, 1, Math.max(1, a + b));
  }
  ctx.fill();
  ctx.globalAlpha = 1;
  ctx.beginPath();
  for (let px = 0; px < w; px++) {
    const r = loud[px] ?? 0;
    if (r > 0.5) ctx.rect(px, mid - r, 1, r * 2);
  }
  ctx.fill();
}

type WaveCtx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** Waveform tiles: 512 px wide, zoom quantized to quarter octaves (PLAN §15). */
const TILE_W = 512;
const TILE_H = 48;
const MAX_TILES = 600;
const tiles = new Map<string, OffscreenCanvas | HTMLCanvasElement>();
const peaksIds = new WeakMap<Int8Array, number>();
let nextPeaksId = 1;

function makeCanvas(w: number, h: number): OffscreenCanvas | HTMLCanvasElement {
  if (typeof OffscreenCanvas !== 'undefined') return new OffscreenCanvas(w, h);
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  return c;
}

function waveTile(
  peaks: Int8Array,
  bucket: number,
  index: number,
  color: string,
  side: Side,
  db: boolean,
): OffscreenCanvas | HTMLCanvasElement | null {
  let id = peaksIds.get(peaks);
  if (id === undefined) {
    id = nextPeaksId++;
    peaksIds.set(peaks, id);
  }
  const key = `${id}|${bucket}|${index}|${color}|${side}|${db}`;
  const hit = tiles.get(key);
  if (hit) {
    // Refresh LRU position.
    tiles.delete(key);
    tiles.set(key, hit);
    return hit;
  }
  const canvas = makeCanvas(TILE_W, TILE_H);
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  const spp = 2 ** (bucket / 4);
  paintPeaks(ctx, peaks, TILE_W, TILE_H, index * TILE_W * spp, spp, side, db, color);
  tiles.set(key, canvas);
  if (tiles.size > MAX_TILES) {
    const oldest = tiles.keys().next().value;
    if (oldest !== undefined) tiles.delete(oldest);
  }
  return canvas;
}

/** Draws `srcFrom`..`srcTo` across `w` pixels from cached tiles; backwards if `srcTo` is the smaller. */
function drawWave(
  ctx: CanvasRenderingContext2D,
  peaks: Int8Array,
  x0: number,
  y: number,
  w: number,
  h: number,
  srcFrom: number,
  srcTo: number,
  color: string,
  side: Side,
  db: boolean,
): void {
  const srcPerPx = Math.abs(srcTo - srcFrom) / w;
  if (w <= 0 || h <= 0 || srcPerPx <= 0) return;
  const back = srcTo < srcFrom;
  const srcStart = Math.min(srcFrom, srcTo);
  const bucket = Math.round(Math.log2(srcPerPx) * 4);
  const spp = 2 ** (bucket / 4);
  const scale = spp / srcPerPx; // tile px -> screen px
  const tileSrc = TILE_W * spp;
  const first = Math.floor(srcStart / tileSrc);
  const last = Math.floor((srcStart + w * srcPerPx) / tileSrc);
  ctx.save();
  ctx.beginPath();
  ctx.rect(x0, y, w, h);
  ctx.clip();
  if (back) {
    ctx.translate(2 * x0 + w, 0);
    ctx.scale(-1, 1);
  }
  for (let i = first; i <= last; i++) {
    const tile = waveTile(peaks, bucket, i, color, side, db);
    if (tile) ctx.drawImage(tile, x0 + (i * tileSrc - srcStart) / srcPerPx, y, TILE_W * scale, h);
  }
  ctx.restore();
}

/** Timecode labels are reused across frames (PLAN §15: text measurement cached). */
const tcCache = new Map<string, string>();
function cachedTimecode(dur: number, fps: { num: number; den: number }): string {
  const key = `${dur}|${fps.num}/${fps.den}`;
  let v = tcCache.get(key);
  if (v === undefined) {
    v = formatTimecode(dur, fps);
    if (tcCache.size > 4096) tcCache.clear();
    tcCache.set(key, v);
  }
  return v;
}

export function drawClips(ctx: CanvasRenderingContext2D, s: Scene): void {
  const v = s.view;
  const t0 = ((v.scrollX - 20) / v.pxPerSec) * FLICKS_PER_SECOND;
  const t1 = ((v.scrollX + v.w) / v.pxPerSec) * FLICKS_PER_SECOND;
  const ghosts = s.fx.ghosts ?? [];
  ctx.save();
  ctx.beginPath();
  ctx.rect(HEADER_W, RULER_H, v.w - HEADER_W, v.h - RULER_H);
  ctx.clip();
  for (const row of s.rows) {
    if (row.y + rowH(row) <= RULER_H || row.y >= v.h) continue;
    const ts = s.tracks[row.id];
    const vis = visibleRange(s.shown.clips(row.id), t0, t1);
    for (const c of vis) {
      const ghost = s.fx.held?.has(c.id) ? ghosts.find((g) => g.clip.id === c.id) : undefined;
      // In the hand and landing right there: drawn once, as the ghost.
      if (ghost && ghost.y === row.y && Math.abs(ghost.start - c.start) < FLICKS_PER_SECOND / 1000) continue;
      drawClip(ctx, s, row, ts, c, ghost ? 0.35 : 1);
    }
    for (const a of vis) if (a.transitionOut) drawTransition(ctx, s, row, a);
    if (ts?.locked) {
      ctx.fillStyle = 'rgba(0,0,0,0.35)';
      ctx.fillRect(HEADER_W, row.y, v.w - HEADER_W, row.h);
      ctx.strokeStyle = 'rgba(255,255,255,0.05)';
      ctx.lineWidth = 2;
      ctx.beginPath();
      for (let x = HEADER_W - row.h; x < v.w; x += 14) {
        ctx.moveTo(x, row.y + row.h);
        ctx.lineTo(x + row.h, row.y);
      }
      ctx.save();
      ctx.clip(new Path2D(`M${HEADER_W} ${row.y}H${v.w}V${row.y + row.h}H${HEADER_W}Z`));
      ctx.stroke();
      ctx.restore();
    }
  }
  // Tracks that a release would make: their clips as bars on a line.
  for (const row of s.shown.extra) {
    ctx.fillStyle = tlTheme.accentSoft;
    ctx.fillRect(HEADER_W, row.y, v.w - HEADER_W, row.h);
    ctx.fillStyle = tlTheme.accent;
    for (const c of visibleRange(s.shown.clips(row.id), t0, t1)) {
      const x0 = timeToX(c.start, v.pxPerSec, v.scrollX);
      ctx.fillRect(x0, row.y + 1, Math.max(3, (c.duration / FLICKS_PER_SECOND) * v.pxPerSec), row.h - 2);
    }
  }
  for (const g of ghosts) {
    const row = s.rows.find((r) => r.id === g.clip.trackId);
    const at: LayoutTrack = {
      id: g.clip.trackId,
      kind: row?.kind ?? (g.clip.kind.type === 'media' ? 'video' : 'text'),
      isMain: false,
      y: g.y,
      h: g.h,
    };
    drawClip(ctx, s, at, undefined, { ...g.clip, start: g.start, duration: g.duration }, 0.85, true);
  }
  ctx.restore();
}

function drawTransition(ctx: CanvasRenderingContext2D, s: Scene, row: LayoutTrack, a: ClipState): void {
  const v = s.view;
  if (!a.transitionOut) return;
  const x = timeToX(s.startOf(a) + a.duration, v.pxPerSec, v.scrollX);
  const half = transitionHalf(a.transitionOut.duration, v.pxPerSec);
  if (x < HEADER_W - half || x > v.w + half) return;
  const on = s.selectedTransition === a.id;
  const y = row.y + row.h / 2;
  roundRect(ctx, x - half, y - 9, half * 2, 18, 4);
  ctx.fillStyle = on ? tlTheme.accent : 'rgba(20,20,22,0.85)';
  ctx.fill();
  ctx.strokeStyle = '#ffffff';
  ctx.lineWidth = 1;
  ctx.stroke();
  // Two triangles that meet at the cut.
  ctx.fillStyle = on ? tlTheme.accentInk : '#fff';
  ctx.beginPath();
  ctx.moveTo(x - 5, y - 4);
  ctx.lineTo(x, y);
  ctx.lineTo(x - 5, y + 4);
  ctx.closePath();
  ctx.moveTo(x + 5, y - 4);
  ctx.lineTo(x, y);
  ctx.lineTo(x + 5, y + 4);
  ctx.closePath();
  ctx.fill();
  if (!shortOfMaterial(s, row, a)) return;
  // Too little of a source is left beyond the cut: a frame stands still or sound stops.
  ctx.fillStyle = '#ffc53d';
  ctx.beginPath();
  ctx.moveTo(x + half - 1, y - 15);
  ctx.lineTo(x + half + 5, y - 5);
  ctx.lineTo(x + half - 7, y - 5);
  ctx.closePath();
  ctx.fill();
  ctx.fillStyle = '#1a1300';
  ctx.fillRect(x + half - 1.5, y - 12, 1.2, 3.6);
  ctx.fillRect(x + half - 1.5, y - 7.6, 1.2, 1.2);
}

/** Whether the transition after `a` reaches past the material of one of its clips. */
function shortOfMaterial(s: Scene, row: LayoutTrack, a: ClipState): boolean {
  const b = s.shown.clips(row.id).find((c) => Math.abs(c.start - (a.start + a.duration)) < 2 && c.id !== a.id);
  const half = (a.transitionOut?.duration ?? 0) / 2;
  const frame = (FLICKS_PER_SECOND * s.fps.den) / s.fps.num;
  return sourceLeft(s, a, 'end') < half - frame || (!!b && sourceLeft(s, b, 'start') < half - frame);
}

/** Material a clip has beyond one of its edges, in timeline time. */
export function sourceLeft(s: Pick<Scene, 'media'>, c: ClipState, edge: 'start' | 'end'): number {
  if (c.kind.type !== 'media' || c.kind.freeze !== null) return Infinity;
  const length = s.media(c.kind.media)?.length;
  if (length == null || c.duration <= 0) return Infinity;
  const from = sourceTimeAt(c.kind, 0, c.duration);
  const to = sourceTimeAt(c.kind, c.duration, c.duration);
  const rate = Math.abs(to - from) / c.duration;
  if (rate <= 0) return Infinity;
  const at = edge === 'end' ? to : from;
  // The source runs on to its end, or backwards to its start.
  const forward = to >= from === (edge === 'end');
  return (forward ? length - at : at) / rate;
}

/** Half the width of a transition's chip. */
export const transitionHalf = (duration: number, pxPerSec: number): number =>
  Math.max(8, ((duration / FLICKS_PER_SECOND) * pxPerSec) / 2);

/** Pieces a clip is cut into where its speed or volume changes along the way. */
const PIECE = 12;

function drawClip(
  ctx: CanvasRenderingContext2D,
  s: Scene,
  lt: LayoutTrack,
  ts: TrackState | undefined,
  c: ClipState,
  alpha: number,
  ghost = false,
): void {
  const v = s.view;
  const start = ghost ? c.start : s.startOf(c);
  const dur = c.duration;
  const look = s.look(c);
  const selected = s.selection.has(c.id);
  const x0 = timeToX(start, v.pxPerSec, v.scrollX);
  const x1 = timeToX(start + dur, v.pxPerSec, v.scrollX);
  const w = Math.max(2, x1 - x0 - 1);
  const y = lt.y;
  const h = lt.h;
  const key = kindKey(c, lt.kind);
  const [body, head] = COLORS[key] ?? COLORS.media ?? ['#333', '#444'];
  const silent = !!ts && ts.kind === 'audio' && !audible(ts, s.tracks);
  const baseAlpha = (c.enabled ? 1 : 0.45) * alpha * (ts?.hidden || silent ? 0.5 : 1);
  if (baseAlpha !== 1) ctx.globalAlpha = baseAlpha;

  const r = Math.min(5, w / 2, h / 2);
  if (w < 6) {
    ctx.fillStyle = body;
    ctx.fillRect(x0, y, w, h);
  } else {
    ctx.beginPath();
    ctx.roundRect(x0, y, w, h, r);
    ctx.fillStyle = body;
    ctx.fill();
  }

  const mc = c.kind.type === 'media' ? c.kind : null;
  const media = mc ? s.media(mc.media) : null;
  const tall = h >= 44;
  const headH = tall ? 16 : h;
  const fs = mc && key !== 'audio' && tall ? s.strip(mc.media) : null;
  const sound = !!mc && !!media?.hasAudio && (key === 'audio' || (tall && !mc.audio.muted));
  const peaks = sound ? s.wave(mc.media) : null;
  const fadeIn = look?.fadeIn ?? mc?.audio.fadeIn ?? 0;
  const fadeOut = look?.fadeOut ?? mc?.audio.fadeOut ?? 0;
  const hasFades = !!mc && !!media?.hasAudio && (fadeIn > 0 || fadeOut > 0);
  const needsClip = !!fs?.images.length || sound || hasFades || !c.enabled;
  const perPx = FLICKS_PER_SECOND / v.pxPerSec;
  const visX0 = Math.max(x0, HEADER_W);
  const visX1 = Math.min(x1, v.w);

  if (needsClip) {
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(x0, y, w, h, r);
    ctx.clip();
  }

  // Pictures: each tile shows the source at its own place, whatever the speed.
  if (mc && fs?.images.length) {
    const thumbTop = y + headH;
    const thumbH = h - headH - (sound ? 12 : 0);
    const tw = Math.max(8, (fs.strip.thumbWidth / fs.strip.thumbHeight) * thumbH);
    for (let x = x0 + Math.max(0, Math.floor((visX0 - x0) / tw)) * tw; x < visX1; x += tw) {
      const src = sourceTimeAt(mc, Math.min(dur, (x - x0) * perPx), dur);
      const idx = Math.max(0, Math.floor(src / FLICKS_PER_SECOND / fs.strip.level));
      const sheet = Math.min(Math.floor(idx / fs.strip.perSheet), fs.images.length - 1);
      const img = fs.images[sheet];
      if (!img?.complete || !img.naturalWidth) continue;
      const cols = Math.max(1, Math.round(img.naturalWidth / fs.strip.thumbWidth));
      const col = fs.strip.perSheet === 1 ? 0 : Math.min(cols - 1, idx % fs.strip.perSheet);
      const sw = fs.strip.perSheet === 1 ? img.naturalWidth : fs.strip.thumbWidth;
      const sh = fs.strip.perSheet === 1 ? img.naturalHeight : fs.strip.thumbHeight;
      ctx.drawImage(img, col * fs.strip.thumbWidth, 0, sw, sh, x, thumbTop, tw, thumbH);
    }
  }

  // Waveform, volume line and fades.
  if (mc && sound) {
    const volume = look?.volume ?? mc.audio.volumeDb;
    const keyed = !!volume.keyframes?.length;
    const gainAt = (t: number): number => {
      const db = evalF(volume, t);
      return db <= -59.5 ? 0.04 : Math.max(0.06, Math.min(1.85, 10 ** (db / 20)));
    };
    if (peaks && mc.freeze === null) {
      const wy = key === 'audio' ? y + 15 : y + h - 12;
      const wh = key === 'audio' ? h - 17 : 12;
      // A tall lane has room for both sides.
      const sides: Side[] = key === 'audio' && wh >= 56 ? ['left', 'right'] : ['both'];
      const each = wh / sides.length;
      const piece = keyed || mc.speed.type === 'curve' ? PIECE : Infinity;
      ctx.save();
      ctx.beginPath();
      ctx.rect(visX0, wy, visX1 - visX0, wh);
      ctx.clip();
      for (let x = visX0; x < visX1; x += piece) {
        const to = Math.min(visX1, x + piece);
        const ta = (x - x0) * perPx;
        const tb = (to - x0) * perPx;
        const g = each * gainAt((ta + tb) / 2);
        sides.forEach((side, k) =>
          drawWave(
            ctx,
            peaks,
            x,
            wy + k * each + (each - g) / 2,
            to - x,
            g,
            sourceTimeAt(mc, ta, dur),
            sourceTimeAt(mc, tb, dur),
            key === 'audio' ? '#4aa3ff' : 'rgba(150,220,225,0.9)',
            side,
            s.waveDb,
          ),
        );
      }
      ctx.restore();
    }
    if (hasFades) {
      ctx.fillStyle = 'rgba(0,0,0,0.38)';
      const fi = Math.min(w, fadeIn / perPx);
      const fo = Math.min(w, fadeOut / perPx);
      if (fi > 0.5) {
        ctx.beginPath();
        ctx.moveTo(x0, y);
        ctx.lineTo(x0 + fi, y);
        ctx.lineTo(x0, y + h);
        ctx.fill();
      }
      if (fo > 0.5) {
        ctx.beginPath();
        ctx.moveTo(x0 + w, y);
        ctx.lineTo(x0 + w - fo, y);
        ctx.lineTo(x0 + w, y + h);
        ctx.fill();
      }
    }
    if (!mc.audio.muted && w >= 12) {
      const active = s.hoverVolume === c.id || look?.volume !== undefined;
      ctx.strokeStyle = active ? '#00e5ee' : key === 'audio' ? 'rgba(255,255,255,0.72)' : 'rgba(210,248,250,0.6)';
      ctx.lineWidth = active ? 2 : 1.25;
      ctx.beginPath();
      const lineAt = (x: number): number => volumeLineY(lt, evalF(volume, (x - x0) * perPx));
      const from = Math.max(x0 + 2, HEADER_W);
      const to = Math.min(x0 + w - 2, v.w);
      if (keyed) {
        ctx.moveTo(from, lineAt(from));
        for (let x = from + 4; x < to; x += 4) ctx.lineTo(x, lineAt(x));
        ctx.lineTo(to, lineAt(to));
      } else {
        const vy = Math.round(lineAt(from)) + 0.5;
        ctx.moveTo(from, vy);
        ctx.lineTo(to, vy);
      }
      ctx.stroke();
      if (keyed && (selected || active)) {
        ctx.fillStyle = active ? '#00e5ee' : '#ffffff';
        for (const k of volume.keyframes ?? []) {
          ctx.beginPath();
          ctx.arc(x0 + k.t / perPx, volumeLineY(lt, k.value), 3.5, 0, Math.PI * 2);
          ctx.fill();
        }
      }
    }
    if (key === 'audio' && selected && w >= 40) {
      ctx.fillStyle = '#ffffff';
      ctx.strokeStyle = '#0e2847';
      ctx.lineWidth = 1.2;
      for (const hx of fadeHandles(x0, w, fadeIn / perPx, fadeOut / perPx)) {
        ctx.beginPath();
        ctx.arc(hx, y + FADE_Y, 3.8, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
    }
  }

  // Header strip.
  if (tall && w >= 6) {
    ctx.fillStyle = head;
    if (needsClip) {
      ctx.fillRect(x0, y, w, headH);
    } else {
      ctx.beginPath();
      ctx.roundRect(x0, y, w, headH, [r, r, 0, 0]);
      ctx.fill();
    }
  }
  if (!c.enabled) {
    ctx.strokeStyle = 'rgba(0,0,0,0.35)';
    ctx.lineWidth = 3;
    ctx.beginPath();
    for (let x = x0 - h; x < x1; x += 10) {
      ctx.moveTo(x, y + h);
      ctx.lineTo(x + h, y);
    }
    ctx.stroke();
  }

  // Labels & badges (cached sprite blit avoids per-frame Pango shaping).
  const offset = s.offset(c.id);
  const tx = Math.max(x0, HEADER_W) + (c.label ? 14 : 6);
  const maxLabelW = x0 + w - tx - 4;
  if (maxLabelW > 14) {
    const ty = y + (tall ? headH / 2 : h / 2) + 0.5;
    let badges = '';
    if (mc) {
      if (mc.speed.type === 'constant' && mc.speed.rate !== 1) badges += ` ${mc.speed.rate.toFixed(1)}x`;
      if (mc.speed.type === 'curve') badges += t(' Curve');
      if (mc.reversed) badges += ' ⟲';
      if (mc.filter) badges += ' ◐';
      if (mc.effects.length) badges += ' ✦';
      if (mc.animation.in || mc.animation.out || mc.animation.combo || mc.animation.loop) badges += ' ◈';
      if (mc.audio.muted && !mc.audioOnly && media?.hasAudio) badges += ' 🔇';
      if (mc.freeze !== null) badges += ' ❄';
      if (media?.missing) badges += ' ⚠';
    } else if (c.kind.type === 'text') {
      if (c.kind.effects.length) badges += ' ✦';
      if (c.kind.animation.in || c.kind.animation.out || c.kind.animation.combo || c.kind.animation.loop)
        badges += ' ◈';
    } else if (c.kind.type === 'sticker' || c.kind.type === 'shape') {
      if (c.kind.effects?.length) badges += ' ✦';
      if (c.kind.animation.in || c.kind.animation.out || c.kind.animation.combo || c.kind.animation.loop)
        badges += ' ◈';
    }
    const icon =
      (
        {
          text: 'T  ',
          sticker: '★ ',
          shape: '◆ ',
          effect: '✦ ',
          filter: '◐ ',
          adjustment: '⚙ ',
          caption: '❝ ',
          compound: '▣ ',
        } as Record<string, string>
      )[c.kind.type] ?? '';
    const label =
      c.kind.type === 'text'
        ? ((look?.text ?? c.kind.content).split('\n')[0] ?? '')
        : c.kind.type === 'caption'
          ? (look?.text ?? c.kind.text)
          : c.name;
    const text = `${icon}${label}${tall && w > 120 ? `  ${cachedTimecode(dur, s.fps)}` : ''}${badges ? ` ${badges}` : ''}`;
    drawClipLabel(ctx, text, tx, ty, maxLabelW, v.dpr);
  }

  if (c.label && w > 12) {
    ctx.fillStyle = c.label;
    ctx.beginPath();
    ctx.roundRect(Math.max(x0, HEADER_W) + 5, y + (tall ? headH : h) / 2 - 4, 5, 8, 2);
    ctx.fill();
  }
  if (offset && w > 30) {
    const text = `${offset > 0 ? '+' : '−'}${Math.abs(offset)} f`;
    ctx.font = '600 10px Inter, sans-serif';
    const bw = ctx.measureText(text).width + 8;
    const bx = x0 + w - bw - 5;
    ctx.fillStyle = '#d0342c';
    ctx.beginPath();
    ctx.roundRect(bx, y + 2, bw, 13, 3);
    ctx.fill();
    ctx.fillStyle = '#ffffff';
    ctx.textBaseline = 'middle';
    ctx.fillText(text, bx + 4, y + 9);
  }

  // Keyframes: one diamond per moment.
  const keys = w > 10 ? s.keys(c) : [];
  if (keys.length) {
    ctx.fillStyle = selected ? '#ffffff' : 'rgba(255,255,255,0.55)';
    const ky = y + h - KEY_Y;
    let last = -Infinity;
    for (const k of keys) {
      const kx = x0 + k / perPx;
      if (kx - last < 3 || kx < HEADER_W - 5 || kx > v.w + 5) continue;
      last = kx;
      diamond(ctx, kx, ky, selected ? 4 : 3);
    }
  }
  // Markers that belong to the clip: small flags on its upper edge.
  for (const m of c.markers ?? []) {
    const mx = x0 + m.time / perPx;
    if (mx < Math.max(x0, HEADER_W) || mx > x1) continue;
    ctx.fillStyle = m.color;
    ctx.fillRect(mx - 0.75, y + 1, 1.5, h - 2);
    ctx.beginPath();
    ctx.moveTo(mx - 4.5, y + 1);
    ctx.lineTo(mx + 4.5, y + 1);
    ctx.lineTo(mx, y + 8);
    ctx.fill();
  }
  if (needsClip) ctx.restore();

  if (selected || ghost) {
    roundRect(ctx, x0 + 0.75, y + 0.75, w - 1.5, h - 1.5, 5);
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 1.5;
    ctx.stroke();
    if (w > 14) {
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(x0 + 1, y + h / 2 - 8, 3, 16);
      ctx.fillRect(x0 + w - 4, y + h / 2 - 8, 3, 16);
    }
  }
  if (s.fx.target === c.id) {
    roundRect(ctx, x0 + 1, y + 1, w - 2, h - 2, 5);
    ctx.strokeStyle = tlTheme.accent;
    ctx.lineWidth = 2.5;
    ctx.stroke();
  }
  // An edge without any more source behind it.
  if (s.fx.limit?.clip === c.id) {
    ctx.fillStyle = '#ff4d4f';
    ctx.fillRect(s.fx.limit.edge === 'start' ? x0 : x0 + w - 4, y, 4, h);
  }
  if (baseAlpha !== 1) ctx.globalAlpha = 1;

  // One lane per animated property below an opened clip.
  if (lt.lanes && !ghost) {
    s.lanes(c).forEach((lane, i) => {
      const ly = y + h + i * LANE_H;
      ctx.fillStyle = i % 2 ? 'rgba(255,255,255,0.05)' : 'rgba(255,255,255,0.08)';
      ctx.fillRect(x0, ly + 1, w, LANE_H - 2);
      const lx = Math.max(x0, HEADER_W) + 6;
      if (x0 + w - lx > 60) {
        ctx.globalAlpha = 0.6;
        drawClipLabel(ctx, lane.label, lx, ly + LANE_H / 2, 90, v.dpr);
        ctx.globalAlpha = 1;
      }
      for (const k of lane.keys) {
        ctx.fillStyle = k.on ? tlTheme.accent : '#e8e8ee';
        diamond(ctx, x0 + k.t / perPx, ly + LANE_H / 2, k.on ? 5.5 : 4.5);
      }
    });
  }
}

/** Height of the clip's keyframe diamonds above its bottom edge. */
export const KEY_Y = 7;
/** Height of the fade handles below the clip's top edge. */
export const FADE_Y = 18;

/** Centres of the fade handles of a clip at `x0`, `w` wide. */
export const fadeHandles = (x0: number, w: number, fadeIn: number, fadeOut: number): [number, number] => [
  x0 + Math.min(w * 0.45, fadeIn) + 5,
  x0 + w - Math.min(w * 0.45, fadeOut) - 5,
];

function diamond(ctx: CanvasRenderingContext2D, x: number, y: number, r: number): void {
  ctx.beginPath();
  ctx.moveTo(x, y - r);
  ctx.lineTo(x + r, y);
  ctx.lineTo(x, y + r);
  ctx.lineTo(x - r, y);
  ctx.closePath();
  ctx.fill();
}

/** Whether a track is heard: not muted, and solo if any track is. */
export const audible = (t: TrackState, all: Record<string, TrackState>): boolean =>
  !t.muted && (t.solo || !Object.values(all).some((x) => x.solo));

export function drawOverlay(
  ctx: CanvasRenderingContext2D,
  v: View,
  o: { playhead: number; skimmer: number | null; fx: Fx; rows: readonly LayoutTrack[] },
): void {
  const { fx } = o;
  const line = (x: number, style: string, dash: number[] = [], y0 = RULER_H, y1 = v.h, width = 1): void => {
    if (x < HEADER_W || x > v.w) return;
    ctx.strokeStyle = style;
    ctx.lineWidth = width;
    ctx.setLineDash(dash);
    ctx.beginPath();
    ctx.moveTo(Math.round(x) + 0.5, y0);
    ctx.lineTo(Math.round(x) + 0.5, y1);
    ctx.stroke();
    ctx.setLineDash([]);
  };
  const at = (t: number): number => timeToX(t, v.pxPerSec, v.scrollX);
  if (o.skimmer !== null) line(at(o.skimmer), 'rgba(255,90,95,0.85)');
  if (fx.razor) line(fx.razor.x, '#00e5ee', [3, 2], fx.razor.y0, fx.razor.y1, 1.5);
  if (fx.cut) {
    const row = o.rows.find((r) => r.id === fx.cut?.row);
    if (row) line(at(fx.cut.t), tlTheme.accent, [], row.y - 2, row.y + row.h + 2, 4);
  }
  if (fx.marquee) {
    const m = fx.marquee;
    const x = Math.max(HEADER_W, Math.min(m.x0, m.x1));
    const y = Math.max(RULER_H, Math.min(m.y0, m.y1));
    const w = Math.max(m.x0, m.x1) - x;
    const h = Math.max(m.y0, m.y1) - y;
    ctx.fillStyle = tlTheme.accentSoft;
    ctx.strokeStyle = tlTheme.accentLine;
    ctx.lineWidth = 1;
    ctx.fillRect(x, y, w, h);
    ctx.strokeRect(x + 0.5, y + 0.5, w, h);
  }
  if (fx.insertY !== null && fx.insertY !== undefined) {
    ctx.fillStyle = tlTheme.accent;
    ctx.fillRect(HEADER_W, fx.insertY - 1.5, v.w - HEADER_W, 3);
    pill(ctx, v, HEADER_W + 6, fx.insertY - 9, fx.insertLabel ?? t('New track'), 18);
  }
  if (fx.guide) {
    const x = at(fx.guide.t);
    line(x, '#ffd34d', [4, 3]);
    if (x >= HEADER_W && x <= v.w) pill(ctx, v, x + 5, RULER_H + 3, fx.guide.label, 17, '#ffd34d');
  }
  const x = at(o.playhead);
  if (x >= HEADER_W - 1 && x <= v.w) {
    ctx.fillStyle = tlTheme.playhead;
    ctx.fillRect(Math.round(x), RULER_H - 2, 1.2, v.h);
    ctx.beginPath();
    ctx.moveTo(x - 5, 4);
    ctx.lineTo(x + 6, 4);
    ctx.lineTo(x + 6, 14);
    ctx.lineTo(x + 0.5, 20);
    ctx.lineTo(x - 5, 14);
    ctx.closePath();
    ctx.fill();
  }
  if (fx.hud) pill(ctx, v, fx.hud.x + 12, fx.hud.y - 30, fx.hud.text, 22);
}

function pill(
  ctx: CanvasRenderingContext2D,
  v: View,
  x: number,
  y: number,
  text: string,
  h: number,
  border = tlTheme.accent,
): void {
  ctx.font = `600 ${h > 20 ? 11 : 10}px Inter, sans-serif`;
  const w = ctx.measureText(text).width + 14;
  const px = Math.max(HEADER_W + 4, Math.min(v.w - w - 6, x));
  const py = Math.max(2, Math.min(v.h - h - 4, y));
  roundRect(ctx, px, py, w, h, 5);
  ctx.fillStyle = 'rgba(18, 20, 24, 0.92)';
  ctx.fill();
  ctx.strokeStyle = border;
  ctx.lineWidth = 1;
  ctx.stroke();
  ctx.fillStyle = '#f2f6f8';
  ctx.textBaseline = 'middle';
  ctx.fillText(text, px + 7, py + h / 2 + 0.5);
}
