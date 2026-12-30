// Reads samples from a preview frame and draws them as scopes.
import type { PreviewFrame } from '../../core/ipc/backend';

/** Pixels of a picture, one after another: R, G, B, luma, and the two colour differences (0..255). */
export interface Samples {
  w: number;
  h: number;
  rgb: Uint8ClampedArray;
  y: Uint8ClampedArray;
  /** Cb and Cr around 128. */
  c: Uint8ClampedArray;
}

const MAX_W = 320;

export function sample(f: PreviewFrame): Samples | null {
  return f.kind === 'i420' ? fromYuv(f) : fromCanvas(f.canvas);
}

export function fromYuv(f: Extract<PreviewFrame, { kind: 'i420' }>): Samples {
  const step = Math.max(1, Math.ceil(f.width / MAX_W));
  const w = Math.floor(f.width / step);
  const h = Math.floor(f.height / step);
  const out = empty(w, h);
  const u0 = f.yStride * f.height;
  const v0 = u0 + f.cStride * Math.ceil(f.height / 2);
  let i = 0;
  for (let y = 0; y < h; y++) {
    const row = y * step * f.yStride;
    const crow = ((y * step) >> 1) * f.cStride;
    for (let x = 0; x < w; x++, i++) {
      const at = x * step;
      const c = crow + (at >> 1);
      const Y = ((f.data[row + at] ?? 16) - 16) * (255 / 219);
      const U = ((f.data[u0 + c] ?? 128) - 128) * (255 / 224);
      const V = ((f.data[v0 + c] ?? 128) - 128) * (255 / 224);
      out.y[i] = Y;
      out.c[i * 2] = U + 128;
      out.c[i * 2 + 1] = V + 128;
      out.rgb[i * 3] = Y + 1.5748 * V;
      out.rgb[i * 3 + 1] = Y - 0.18732 * U - 0.46812 * V;
      out.rgb[i * 3 + 2] = Y + 1.8556 * U;
    }
  }
  return out;
}

let scratch: HTMLCanvasElement | null = null;
function fromCanvas(src: HTMLCanvasElement | OffscreenCanvas): Samples | null {
  if (!src.width || !src.height) return null;
  const k = Math.min(1, MAX_W / src.width);
  const w = Math.max(1, Math.round(src.width * k));
  const h = Math.max(1, Math.round(src.height * k));
  scratch ??= document.createElement('canvas');
  scratch.width = w;
  scratch.height = h;
  const g = scratch.getContext('2d', { willReadFrequently: true });
  if (!g) return null;
  g.drawImage(src, 0, 0, w, h);
  const d = g.getImageData(0, 0, w, h).data;
  const out = empty(w, h);
  for (let i = 0; i < w * h; i++) {
    const [r, gr, b] = [d[i * 4] ?? 0, d[i * 4 + 1] ?? 0, d[i * 4 + 2] ?? 0];
    const Y = 0.2126 * r + 0.7152 * gr + 0.0722 * b;
    out.rgb.set([r, gr, b], i * 3);
    out.y[i] = Y;
    out.c[i * 2] = (b - Y) / 1.8556 + 128;
    out.c[i * 2 + 1] = (r - Y) / 1.5748 + 128;
  }
  return out;
}

const empty = (w: number, h: number): Samples => ({
  w,
  h,
  rgb: new Uint8ClampedArray(w * h * 3),
  y: new Uint8ClampedArray(w * h),
  c: new Uint8ClampedArray(w * h * 2),
});

export type ScopeKind = 'waveform' | 'parade' | 'vector' | 'histogram';

/** Size of the picture each scope draws. */
export const SCOPE_SIZE: Record<ScopeKind, [number, number]> = {
  waveform: [320, 200],
  parade: [360, 200],
  vector: [220, 220],
  histogram: [256, 160],
};

/** Adds light to a pixel, as a phosphor screen does. */
const glow = (d: Uint8ClampedArray, i: number, r: number, g: number, b: number): void => {
  d[i] = (d[i] ?? 0) + r;
  d[i + 1] = (d[i + 1] ?? 0) + g;
  d[i + 2] = (d[i + 2] ?? 0) + b;
  d[i + 3] = 255;
};
const TINTS = [
  [70, 14, 14],
  [14, 62, 22],
  [22, 34, 80],
] as const;

export function drawScope(kind: ScopeKind, s: Samples, img: ImageData): void {
  const { width: W, height: H, data: d } = img;
  d.fill(0);
  const n = s.w * s.h;
  if (kind === 'waveform')
    for (let i = 0; i < n; i++) {
      const x = Math.floor(((i % s.w) / s.w) * W);
      const y = Math.round((1 - (s.y[i] ?? 0) / 255) * (H - 1));
      glow(d, (y * W + x) * 4, 26, 60, 44);
    }
  else if (kind === 'parade') {
    const third = Math.floor(W / 3);
    for (let i = 0; i < n; i++) {
      const x = Math.floor(((i % s.w) / s.w) * (third - 4)) + 2;
      for (let ch = 0; ch < 3; ch++) {
        const t = TINTS[ch] ?? TINTS[0];
        const y = Math.round((1 - (s.rgb[i * 3 + ch] ?? 0) / 255) * (H - 1));
        glow(d, (y * W + x + ch * third) * 4, t[0], t[1], t[2]);
      }
    }
  } else if (kind === 'vector')
    for (let i = 0; i < n; i++) {
      const x = Math.round(((s.c[i * 2] ?? 128) / 255) * (W - 1));
      const y = Math.round((1 - (s.c[i * 2 + 1] ?? 128) / 255) * (H - 1));
      glow(
        d,
        (y * W + x) * 4,
        (s.rgb[i * 3] ?? 0) / 5 + 8,
        (s.rgb[i * 3 + 1] ?? 0) / 5 + 8,
        (s.rgb[i * 3 + 2] ?? 0) / 5 + 8,
      );
    }
  else {
    const bins = histogram(s);
    const top = Math.max(1, ...bins.map((b) => [...b].sort((a, c) => c - a)[3] ?? 1));
    bins.forEach((b, ch) => {
      const t = ch < 3 ? (TINTS[ch] ?? TINTS[0]).map((v) => v * 1.9) : [40, 40, 40];
      for (let x = 0; x < W; x++) {
        const v = Math.sqrt((b[Math.floor((x / W) * 256)] ?? 0) / top);
        for (let y = H - Math.round(Math.min(1, v) * H); y < H; y++)
          glow(d, (y * W + x) * 4, t[0] ?? 0, t[1] ?? 0, t[2] ?? 0);
      }
    });
  }
}

/** Counts per brightness for red, green, blue and luma. */
export function histogram(s: Samples): Uint32Array[] {
  const bins = [0, 1, 2, 3].map(() => new Uint32Array(256));
  const [r, g, b, l] = bins as [Uint32Array, Uint32Array, Uint32Array, Uint32Array];
  const add = (a: Uint32Array, v = 0): void => {
    a[v] = (a[v] ?? 0) + 1;
  };
  for (let i = 0; i < s.w * s.h; i++) {
    add(r, s.rgb[i * 3]);
    add(g, s.rgb[i * 3 + 1]);
    add(b, s.rgb[i * 3 + 2]);
    add(l, s.y[i]);
  }
  return bins;
}
