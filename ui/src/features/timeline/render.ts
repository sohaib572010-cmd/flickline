// Canvas2D timeline painters (ADR-0008). Three layers: background (lanes,
// ruler), content (clips) and overlay (playhead, skimmer, guides, ghosts).
import type { ClipState, TrackState } from '../../core/store/project';
import type { Filmstrip } from '../../core/ipc/backend';
import { FLICKS_PER_SECOND, formatRuler, formatTimecode } from '../../core/time';
import { HEADER_W, RULER_H, rulerStep, timeToX, visibleRange, volumeLineY, type LayoutTrack } from './geometry';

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
  markers: { time: number; color: string; label: string }[],
  inOut: [number | null, number | null],
): void {
  // Lanes (culled to vertical viewport).
  const laneW = v.w - HEADER_W;
  ctx.fillStyle = tlTheme.lane;
  for (const t of tracks) {
    if (t.y + t.h <= RULER_H || t.y >= v.h) continue;
    if (t.isMain) continue;
    ctx.fillRect(HEADER_W, t.y, laneW, t.h);
  }
  for (const t of tracks) {
    if (!t.isMain || t.y + t.h <= RULER_H || t.y >= v.h) continue;
    ctx.fillStyle = tlTheme.mainLane;
    ctx.fillRect(HEADER_W, t.y, laneW, t.h);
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
  // Markers.
  for (const m of markers) {
    const x = timeToX(m.time, v.pxPerSec, v.scrollX);
    if (x < HEADER_W || x > v.w) continue;
    ctx.fillStyle = m.color;
    ctx.beginPath();
    ctx.moveTo(x, RULER_H - 12);
    ctx.lineTo(x + 7, RULER_H - 12);
    ctx.lineTo(x + 7, RULER_H - 6);
    ctx.lineTo(x, RULER_H - 3);
    ctx.closePath();
    ctx.fill();
  }
  // Header column background.
  ctx.fillStyle = tlTheme.header;
  ctx.fillRect(0, 0, HEADER_W, v.h);
}

export interface MediaVisuals {
  filmstrip(mediaId: string): { strip: Filmstrip; images: HTMLImageElement[] } | null;
  waveform(mediaId: string): Int8Array | null;
}

export interface ClipDraw {
  clip: ClipState;
  /** Override start/duration while dragging. */
  start?: number;
  duration?: number;
  /** Override volume (dB) while dragging the volume rubber-band line. */
  volumeDb?: number;
  /** Override fade in/out (flicks) while dragging fade handles. */
  fadeIn?: number;
  fadeOut?: number;
  ghost?: boolean;
}

function kindKey(c: ClipState, trackKind: string): string {
  if (c.kind.type === 'media' && (trackKind === 'audio' || c.kind.audioOnly)) return 'audio';
  return c.kind.type;
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number): void {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, Math.min(r, w / 2, h / 2));
}

/** Renders peaks for `w` px starting at source `srcStart` (one bar per px). */
function paintPeaks(ctx: WaveCtx, peaks: Int8Array, w: number, h: number, srcStart: number, srcPerPx: number): void {
  // Level 0 = one min/max pair per 256 samples at 48 kHz (187.5 pairs/s).
  const pairsPerSec = 48000 / 256;
  const mid = h / 2;
  const k = pairsPerSec / FLICKS_PER_SECOND;
  for (let px = 0; px < w; px++) {
    const s0 = Math.floor((srcStart + px * srcPerPx) * k);
    const s1 = Math.max(s0 + 1, Math.floor((srcStart + (px + 1) * srcPerPx) * k));
    let mn = 0;
    let mx = 0;
    for (let i = Math.max(0, s0); i < s1 && i * 2 + 1 < peaks.length; i++) {
      mn = Math.min(mn, peaks[i * 2] ?? 0);
      mx = Math.max(mx, peaks[i * 2 + 1] ?? 0);
    }
    const a = (mx / 127) * mid;
    const b = (mn / 127) * mid;
    ctx.rect(px, mid - a, 1, Math.max(1, a - b));
  }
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
): OffscreenCanvas | HTMLCanvasElement | null {
  let id = peaksIds.get(peaks);
  if (id === undefined) {
    id = nextPeaksId++;
    peaksIds.set(peaks, id);
  }
  const key = `${id}|${bucket}|${index}|${color}`;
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
  ctx.fillStyle = color;
  ctx.beginPath();
  paintPeaks(ctx, peaks, TILE_W, TILE_H, index * TILE_W * spp, spp);
  ctx.fill();
  tiles.set(key, canvas);
  if (tiles.size > MAX_TILES) {
    const oldest = tiles.keys().next().value;
    if (oldest !== undefined) tiles.delete(oldest);
  }
  return canvas;
}

/** Draws a waveform lane from cached tiles (scaled within a quarter-octave bucket). */
function drawWave(
  ctx: CanvasRenderingContext2D,
  peaks: Int8Array,
  x0: number,
  y: number,
  w: number,
  h: number,
  srcStart: number,
  srcPerPx: number,
  color: string,
): void {
  if (w <= 0 || srcPerPx <= 0) return;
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
  for (let i = first; i <= last; i++) {
    const tile = waveTile(peaks, bucket, i, color);
    if (!tile) continue;
    const dx = x0 + (i * tileSrc - srcStart) / srcPerPx;
    ctx.drawImage(tile, dx, y, TILE_W * scale, h);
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

export function drawClips(
  ctx: CanvasRenderingContext2D,
  v: View,
  tracks: LayoutTrack[],
  trackState: Record<string, TrackState>,
  clipsOf: (trackId: string) => ClipState[],
  selection: Set<string>,
  selectedTransition: string | null,
  overrides: Map<string, ClipDraw>,
  mediaVis: MediaVisuals,
  mediaName: (id: string) => { kind: string; missing: boolean; hasAudio: boolean } | null,
  fpsR: { num: number; den: number },
  keyframesOf: (c: ClipState) => number[],
  hoveredVolumeClipId: string | null = null,
): void {
  const t0 = ((v.scrollX - 20) / v.pxPerSec) * FLICKS_PER_SECOND;
  const t1 = ((v.scrollX + v.w) / v.pxPerSec) * FLICKS_PER_SECOND;
  ctx.save();
  ctx.beginPath();
  ctx.rect(HEADER_W, RULER_H, v.w - HEADER_W, v.h - RULER_H);
  ctx.clip();
  for (const lt of tracks) {
    // Vertical viewport culling.
    if (lt.y + lt.h <= RULER_H || lt.y >= v.h) continue;
    const ts = trackState[lt.id];
    const list = clipsOf(lt.id);
    const vis = visibleRange(list, t0, t1);
    for (const c of vis) {
      const ov = overrides.get(c.id);
      if (ov?.ghost) continue;
      drawClip(
        ctx,
        v,
        lt,
        ts,
        ov ?? { clip: c },
        selection.has(c.id),
        mediaVis,
        mediaName,
        fpsR,
        keyframesOf,
        hoveredVolumeClipId === c.id,
      );
    }
    // Transition chips at cuts (only over visible clips).
    for (let i = 0; i < vis.length; i++) {
      const a = vis[i];
      if (!a?.transitionOut) continue;
      const x = timeToX(a.start + a.duration, v.pxPerSec, v.scrollX);
      if (x < HEADER_W - 20 || x > v.w + 20) continue;
      const half = Math.max(7, ((a.transitionOut.duration / FLICKS_PER_SECOND) * v.pxPerSec) / 2);
      const y = lt.y + lt.h / 2;
      roundRect(ctx, x - half, y - 9, half * 2, 18, 4);
      ctx.fillStyle = selectedTransition === a.id ? tlTheme.accent : 'rgba(20,20,22,0.85)';
      ctx.fill();
      ctx.strokeStyle = '#ffffff';
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.fillStyle = selectedTransition === a.id ? tlTheme.accentInk : '#fff';
      ctx.font = '10px sans-serif';
      ctx.textAlign = 'center';
      ctx.fillText('⋈', x, y + 0.5);
      ctx.textAlign = 'left';
      ctx.font = '11px Inter, sans-serif';
    }
    if (ts?.locked) {
      ctx.fillStyle = 'rgba(0,0,0,0.35)';
      ctx.fillRect(HEADER_W, lt.y, v.w - HEADER_W, lt.h);
    }
  }
  // Dragged clips (ghosts) on top.
  for (const d of overrides.values()) {
    if (!d.ghost) continue;
    const lt = tracks.find((t) => t.id === d.clip.trackId) ?? tracks[0];
    if (lt) drawClip(ctx, v, lt, trackState[lt.id], d, true, mediaVis, mediaName, fpsR, keyframesOf, false);
  }
  ctx.restore();
}

function drawClip(
  ctx: CanvasRenderingContext2D,
  v: View,
  lt: LayoutTrack,
  ts: TrackState | undefined,
  d: ClipDraw,
  selected: boolean,
  mediaVis: MediaVisuals,
  mediaName: (id: string) => { kind: string; missing: boolean; hasAudio: boolean } | null,
  fpsR: { num: number; den: number },
  keyframesOf: (c: ClipState) => number[],
  volumeHover: boolean,
): void {
  const c = d.clip;
  const start = d.start ?? c.start;
  const dur = d.duration ?? c.duration;
  const x0 = timeToX(start, v.pxPerSec, v.scrollX);
  const x1 = timeToX(start + dur, v.pxPerSec, v.scrollX);
  const w = Math.max(2, x1 - x0 - 1);
  const y = lt.y;
  const h = lt.h;
  const key = kindKey(c, lt.kind);
  const [body, head] = COLORS[key] ?? COLORS.media ?? ['#333', '#444'];
  const baseAlpha = (c.enabled ? 1 : 0.45) * (d.ghost ? 0.75 : 1) * (ts?.hidden ? 0.5 : 1);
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
  const media = mc ? mediaName(mc.media) : null;
  const tall = h >= 44;
  const headH = tall ? 16 : h;
  const fs = mc && key !== 'audio' && tall ? mediaVis.filmstrip(mc.media) : null;
  const hasWave =
    mc && !!media?.hasAudio && (key === 'audio' || (tall && !mc.audio.muted)) ? mediaVis.waveform(mc.media) : null;
  const hasAudioLane = !!mc && !!media?.hasAudio && !mc.audio.muted && (key === 'audio' || tall);
  const fadeIn = d.fadeIn ?? mc?.audio.fadeIn ?? 0;
  const fadeOut = d.fadeOut ?? mc?.audio.fadeOut ?? 0;
  const hasFades = !!mc && !!media?.hasAudio && (fadeIn > 0 || fadeOut > 0);
  const needsClip = (!!fs && fs.images.length > 0) || !!hasWave || hasFades || hasAudioLane || !c.enabled;

  if (needsClip) {
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(x0, y, w, h, r);
    ctx.clip();
  }

  // Filmstrip.
  if (mc && key !== 'audio' && tall && fs && fs.images.length) {
    const thumbTop = y + headH;
    const thumbH = h - headH - (media?.hasAudio && !mc.audio.muted ? 10 : 0);
    const tw = (fs.strip.thumbWidth / fs.strip.thumbHeight) * thumbH;
    const rate = mc.speed.type === 'constant' ? mc.speed.rate : 1;
    for (let x = Math.max(x0, HEADER_W - tw); x < Math.min(x1, v.w); x += tw) {
      const local = ((x - x0) / v.pxPerSec) * FLICKS_PER_SECOND;
      const src = mc.freeze ?? mc.sourceIn + local * rate;
      const idx = Math.max(0, Math.floor(src / FLICKS_PER_SECOND / fs.strip.level));
      const sheet = Math.floor(idx / fs.strip.perSheet);
      const img = fs.images[Math.min(sheet, fs.images.length - 1)];
      const col = idx % fs.strip.perSheet;
      if (img?.complete && img.naturalWidth)
        ctx.drawImage(
          img,
          col * fs.strip.thumbWidth,
          0,
          fs.strip.thumbWidth,
          fs.strip.thumbHeight,
          x,
          thumbTop,
          tw,
          thumbH,
        );
    }
  } else if (mc && key !== 'audio' && tall && (media?.kind === 'image' || media?.kind === 'animatedImage')) {
    const thumbTop = y + headH;
    const thumbH = h - headH - (media?.hasAudio && !mc.audio.muted ? 10 : 0);
    ctx.fillStyle = 'rgba(255,255,255,0.05)';
    ctx.fillRect(x0, thumbTop, w, thumbH);
  }

  // Waveform, interactive volume line & fades.
  if (mc && media?.hasAudio && (key === 'audio' || (tall && !mc.audio.muted))) {
    const volDb = d.volumeDb ?? mc.audio.volumeDb.base;
    if (hasWave) {
      const rate = mc.speed.type === 'constant' ? mc.speed.rate : 1;
      const wy = key === 'audio' ? y + 15 : y + h - 12;
      const wh = key === 'audio' ? h - 17 : 12;
      const gain = volDb <= -59.5 ? 0.04 : Math.max(0.06, Math.min(1.85, Math.pow(10, volDb / 20)));
      const drawH = wh * gain;
      const drawY = wy + (wh - drawH) / 2;
      const visX0 = Math.max(x0, HEADER_W);
      const visX1 = Math.min(x1, v.w);
      const srcStart = mc.sourceIn + ((visX0 - x0) / v.pxPerSec) * FLICKS_PER_SECOND * rate;
      ctx.save();
      ctx.beginPath();
      ctx.rect(visX0, wy, visX1 - visX0, wh);
      ctx.clip();
      drawWave(
        ctx,
        hasWave,
        visX0,
        drawY,
        visX1 - visX0,
        drawH,
        srcStart,
        (FLICKS_PER_SECOND / v.pxPerSec) * rate,
        key === 'audio' ? '#4aa3ff' : 'rgba(150,220,225,0.75)',
      );
      ctx.restore();
    }
    if (hasFades) {
      ctx.fillStyle = 'rgba(0,0,0,0.38)';
      const fi = Math.min(w / 2, (fadeIn / FLICKS_PER_SECOND) * v.pxPerSec);
      const fo = Math.min(w / 2, (fadeOut / FLICKS_PER_SECOND) * v.pxPerSec);
      if (fi > 0.5) {
        ctx.beginPath();
        ctx.moveTo(x0, y);
        ctx.lineTo(x0 + fi, y);
        ctx.lineTo(x0, y + h);
        ctx.fill();
      }
      if (fo > 0.5) {
        ctx.beginPath();
        ctx.moveTo(x1, y);
        ctx.lineTo(x1 - fo, y);
        ctx.lineTo(x1, y + h);
        ctx.fill();
      }
    }
    // Interactive volume rubber-band line (CapCut-style direct timeline audio slider).
    if (!mc.audio.muted && w >= 12) {
      const vy = Math.round(volumeLineY(lt, volDb)) + 0.5;
      const activeVol = volumeHover || d.volumeDb !== undefined;
      ctx.save();
      ctx.strokeStyle = activeVol ? '#00e5ee' : key === 'audio' ? 'rgba(255,255,255,0.72)' : 'rgba(210,248,250,0.6)';
      ctx.lineWidth = activeVol ? 2 : 1.25;
      ctx.beginPath();
      ctx.moveTo(Math.max(x0 + 2, HEADER_W), vy);
      ctx.lineTo(Math.min(x0 + w - 2, v.w), vy);
      ctx.stroke();
      ctx.restore();
    }
    // Fade-in / fade-out drag handles on audio clips when selected.
    if (key === 'audio' && selected && w >= 40) {
      const fiX = x0 + Math.min(w * 0.45, (fadeIn / FLICKS_PER_SECOND) * v.pxPerSec) + 5;
      const foX = x0 + w - Math.min(w * 0.45, (fadeOut / FLICKS_PER_SECOND) * v.pxPerSec) - 5;
      const fy = y + 18;
      ctx.fillStyle = '#ffffff';
      ctx.strokeStyle = '#0e2847';
      ctx.lineWidth = 1.2;
      for (const hx of [fiX, foX]) {
        ctx.beginPath();
        ctx.arc(hx, fy, 3.8, 0, Math.PI * 2);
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
  const tx = Math.max(x0, HEADER_W) + 6;
  const maxLabelW = x0 + w - tx - 4;
  if (maxLabelW > 14) {
    const ty = y + (tall ? headH / 2 : h / 2) + 0.5;
    let badges = '';
    if (mc) {
      if (mc.speed.type === 'constant' && mc.speed.rate !== 1) badges += ` ${mc.speed.rate.toFixed(1)}x`;
      if (mc.speed.type === 'curve') badges += ' Curve';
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
    } else if (c.kind.type === 'sticker') {
      if (c.kind.animation.in || c.kind.animation.out || c.kind.animation.combo || c.kind.animation.loop)
        badges += ' ◈';
    }
    const icon =
      (
        {
          text: 'T  ',
          sticker: '★ ',
          effect: '✦ ',
          filter: '◐ ',
          adjustment: '⚙ ',
          caption: '❝ ',
          compound: '▣ ',
        } as Record<string, string>
      )[c.kind.type] ?? '';
    const label =
      c.kind.type === 'text' ? (c.kind.content.split('\n')[0] ?? '') : c.kind.type === 'caption' ? c.kind.text : c.name;
    const text = `${icon}${label}${tall && w > 120 ? `  ${cachedTimecode(dur, fpsR)}` : ''}${badges ? ` ${badges}` : ''}`;
    drawClipLabel(ctx, text, tx, ty, maxLabelW, v.dpr);
  }

  // Keyframe diamonds.
  if (selected) {
    ctx.fillStyle = '#ffffff';
    for (const k of keyframesOf(c)) {
      const kx = x0 + (k / FLICKS_PER_SECOND) * v.pxPerSec;
      const ky = y + h - 7;
      ctx.beginPath();
      ctx.moveTo(kx, ky - 4);
      ctx.lineTo(kx + 4, ky);
      ctx.lineTo(kx, ky + 4);
      ctx.lineTo(kx - 4, ky);
      ctx.closePath();
      ctx.fill();
    }
  }
  if (needsClip) ctx.restore();

  // Outline.
  if (selected) {
    roundRect(ctx, x0 + 0.75, y + 0.75, w - 1.5, h - 1.5, 5);
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 1.5;
    ctx.stroke();
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(x0 + 1, y + h / 2 - 8, 3, 16);
    ctx.fillRect(x0 + w - 4, y + h / 2 - 8, 3, 16);
  }
  if (baseAlpha !== 1) ctx.globalAlpha = 1;
}

export function drawOverlay(
  ctx: CanvasRenderingContext2D,
  v: View,
  playhead: number,
  skimmer: number | null,
  guide: number | null,
  marquee: { x0: number; y0: number; x1: number; y1: number } | null,
  dropLine: { y: number; x0: number; x1: number } | null,
  razor: { x: number; y0: number; y1: number } | null = null,
  hudPill: { x: number; y: number; text: string } | null = null,
): void {
  if (skimmer !== null) {
    const x = timeToX(skimmer, v.pxPerSec, v.scrollX);
    if (x >= HEADER_W) {
      ctx.strokeStyle = 'rgba(255,90,95,0.85)';
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x + 0.5, RULER_H);
      ctx.lineTo(x + 0.5, v.h);
      ctx.stroke();
    }
  }
  if (razor && razor.x >= HEADER_W) {
    ctx.save();
    ctx.strokeStyle = '#00e5ee';
    ctx.lineWidth = 1.5;
    ctx.setLineDash([3, 2]);
    ctx.beginPath();
    ctx.moveTo(Math.round(razor.x) + 0.5, razor.y0);
    ctx.lineTo(Math.round(razor.x) + 0.5, razor.y1);
    ctx.stroke();
    ctx.restore();
  }
  if (guide !== null) {
    const x = timeToX(guide, v.pxPerSec, v.scrollX);
    ctx.strokeStyle = '#ffd34d';
    ctx.setLineDash([4, 3]);
    ctx.beginPath();
    ctx.moveTo(x + 0.5, RULER_H);
    ctx.lineTo(x + 0.5, v.h);
    ctx.stroke();
    ctx.setLineDash([]);
  }
  if (marquee) {
    ctx.fillStyle = tlTheme.accentSoft;
    ctx.strokeStyle = tlTheme.accentLine;
    const x = Math.min(marquee.x0, marquee.x1);
    const y = Math.min(marquee.y0, marquee.y1);
    ctx.fillRect(x, y, Math.abs(marquee.x1 - marquee.x0), Math.abs(marquee.y1 - marquee.y0));
    ctx.strokeRect(x + 0.5, y + 0.5, Math.abs(marquee.x1 - marquee.x0), Math.abs(marquee.y1 - marquee.y0));
  }
  if (dropLine) {
    ctx.fillStyle = tlTheme.accent;
    ctx.fillRect(dropLine.x0, dropLine.y - 1, dropLine.x1 - dropLine.x0, 2);
  }
  const x = timeToX(playhead, v.pxPerSec, v.scrollX);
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
  if (hudPill) {
    ctx.save();
    ctx.font = '600 11px Inter, sans-serif';
    const tw = ctx.measureText(hudPill.text).width;
    const pw = tw + 14;
    const ph = 22;
    const px = Math.max(HEADER_W + 6, Math.min(v.w - pw - 6, hudPill.x + 12));
    const py = Math.max(RULER_H + 4, Math.min(v.h - ph - 4, hudPill.y - ph - 8));
    roundRect(ctx, px, py, pw, ph, 5);
    ctx.fillStyle = 'rgba(18, 20, 24, 0.92)';
    ctx.fill();
    ctx.strokeStyle = tlTheme.accent;
    ctx.lineWidth = 1;
    ctx.stroke();
    ctx.fillStyle = '#f2f6f8';
    ctx.textBaseline = 'middle';
    ctx.fillText(hudPill.text, px + 7, py + ph / 2);
    ctx.restore();
  }
}
