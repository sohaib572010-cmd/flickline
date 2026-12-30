// Colours as the project stores them (display values, 0..1) and as people pick them.
import { createSignal } from 'solid-js';
import type { Color, Vec2 } from './ipc/model';

export interface Hsv {
  h: number;
  s: number;
  v: number;
}

const byte = (v: number): number => Math.round(Math.max(0, Math.min(1, v)) * 255);

export const hexOf = (c: Color | undefined): string =>
  c ? `#${[c.r, c.g, c.b].map((v) => byte(v).toString(16).padStart(2, '0')).join('')}` : '#ffffff';

/** `#rgb`, `#rrggbb` or `#rrggbbaa`, with or without `#`. */
export function parseHex(text: string, alpha = 1): Color | null {
  let h = text.trim().replace(/^#/, '');
  if (h.length === 3) h = h.replace(/./g, '$&$&');
  if (!/^([0-9a-f]{6}|[0-9a-f]{8})$/i.test(h)) return null;
  const at = (i: number): number => parseInt(h.slice(i, i + 2), 16) / 255;
  return { r: at(0), g: at(2), b: at(4), a: h.length === 8 ? at(6) : alpha };
}
export const colorOf = (hex: string, a = 1): Color => parseHex(hex, a) ?? { r: 1, g: 1, b: 1, a };

export const cssOf = (c: Color): string => `rgb(${byte(c.r)} ${byte(c.g)} ${byte(c.b)} / ${c.a})`;

export function toHsv(c: Color): Hsv {
  const max = Math.max(c.r, c.g, c.b);
  const d = max - Math.min(c.r, c.g, c.b);
  let h = 0;
  if (d > 0) {
    if (max === c.r) h = ((c.g - c.b) / d) % 6;
    else if (max === c.g) h = (c.b - c.r) / d + 2;
    else h = (c.r - c.g) / d + 4;
  }
  return { h: (h * 60 + 360) % 360, s: max > 0 ? d / max : 0, v: max };
}

export function fromHsv({ h, s, v }: Hsv, a: number): Color {
  const f = (n: number): number => {
    const k = (n + h / 60) % 6;
    return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));
  };
  return { r: f(5), g: f(3), b: f(1), a };
}

/** The colours used in clips, the most used first. */
export function colorsIn(clips: readonly unknown[], max = 14): string[] {
  const count = new Map<string, number>();
  const visit = (v: unknown): void => {
    if (!v || typeof v !== 'object') return;
    const c = v as Partial<Color>;
    if (typeof c.r === 'number' && typeof c.g === 'number' && typeof c.b === 'number') {
      const hex = hexOf(c as Color);
      count.set(hex, (count.get(hex) ?? 0) + 1);
    } else for (const x of Object.values(v)) visit(x);
  };
  // Defaults of parts that are switched off are not colours of the project.
  for (const c of clips) visit((c as { kind?: unknown }).kind);
  return [...count]
    .sort((a, b) => b[1] - a[1])
    .slice(0, max)
    .map(([hex]) => hex);
}

const KEY = 'flickline.recentColors';
const stored = (): string[] => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string').slice(0, 14) : [];
  } catch {
    return [];
  }
};
const [recentColors, setRecent] = createSignal<string[]>(stored());
export { recentColors };
export function rememberColor(c: Color): void {
  const hex = hexOf(c);
  const next = [hex, ...recentColors().filter((x) => x !== hex)].slice(0, 14);
  setRecent(next);
  localStorage.setItem(KEY, JSON.stringify(next));
}

/** A place on the canvas (0 to 1) and the colour shown there. */
export interface Picked {
  color: Color;
  at: Vec2;
}
/** Someone waits for a place on the preview; the next click on it delivers. */
const [colorRequest, setColorRequest] = createSignal<((p: Picked | null) => void) | null>(null);
export { colorRequest };
export function pickPlace(): Promise<Picked | null> {
  colorRequest()?.(null);
  return new Promise((done) => {
    setColorRequest(() => (p: Picked | null): void => {
      setColorRequest(null);
      done(p);
    });
  });
}
export const pickFromCanvas = (): Promise<Color | null> => pickPlace().then((p) => p?.color ?? null);
