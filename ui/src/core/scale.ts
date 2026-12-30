// Size of the whole interface, 80 to 150 %. The web view zooms the page, so
// all pointer coordinates stay in CSS pixels.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import { clamp } from './util';

const LS_KEY = 'flickline.scale';
export const SCALES = [80, 90, 100, 110, 125, 150] as const;

const stored = (): number => {
  try {
    return clamp(Number(localStorage.getItem(LS_KEY) ?? 100) || 100, 80, 150);
  } catch {
    return 100;
  }
};
const [scale, setSignal] = createSignal(stored());

/** In percent. */
export const uiScale = scale;

export function setUiScale(percent: number): void {
  setSignal(clamp(percent, 80, 150));
  try {
    localStorage.setItem(LS_KEY, String(scale()));
  } catch {
    /* storage unavailable */
  }
  void api().setZoom(scale() / 100);
  // Pictures and the timeline are drawn for the new number of pixels.
  requestAnimationFrame(() => window.dispatchEvent(new Event('resize')));
}

export function initScale(): void {
  if (scale() !== 100) void api().setZoom(scale() / 100);
}

/** WebKit leaves the page zoom out of `devicePixelRatio`, Chromium does not. */
const separate = !/Chrome|Edg/.test(navigator.userAgent);

/** Screen pixels per CSS pixel. */
export const pixelRatio = (): number => (window.devicePixelRatio || 1) * (separate ? scale() / 100 : 1);
