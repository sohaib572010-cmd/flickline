// Color theme: "system" follows the OS preference, otherwise a fixed theme.
// The resolved theme is written to <html data-theme>, which selects the token
// set in styles/tokens.css. Canvas painters subscribe via `themeVersion`.
import { createSignal } from 'solid-js';

export type ThemePref = 'system' | 'dark' | 'light';
export type Theme = 'dark' | 'light';

const LS_KEY = 'flickline.theme';

function readPref(): ThemePref {
  try {
    const v = localStorage.getItem(LS_KEY);
    if (v === 'dark' || v === 'light' || v === 'system') return v;
  } catch {
    /* storage unavailable */
  }
  return 'system';
}

const media =
  typeof window !== 'undefined' && window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null;

const [pref, setPrefSignal] = createSignal<ThemePref>(readPref());
const [resolved, setResolved] = createSignal<Theme>('dark');
const [version, setVersion] = createSignal(0);

/** The user's preference ("system" | "dark" | "light"). */
export const themePref = pref;
/** The theme actually shown. */
export const theme = resolved;
/** Bumped after every applied theme change (for canvases that cache colors). */
export const themeVersion = version;

const listeners = new Set<() => void>();
/** Registers a callback run synchronously after the theme tokens change. */
export function onThemeChange(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

function apply(): void {
  const p = pref();
  const t: Theme = p === 'system' ? (media?.matches ? 'light' : 'dark') : p;
  document.documentElement.dataset.theme = t;
  setResolved(t);
  for (const fn of listeners) fn();
  setVersion((n) => n + 1);
}

export function setThemePref(p: ThemePref): void {
  setPrefSignal(p);
  try {
    localStorage.setItem(LS_KEY, p);
  } catch {
    /* storage unavailable */
  }
  apply();
}

/** Toggles between dark and light (leaving "system"). */
export function toggleTheme(): void {
  setThemePref(resolved() === 'dark' ? 'light' : 'dark');
}

/** Applies the stored theme; call once before the first render. */
export function initTheme(): void {
  apply();
  media?.addEventListener('change', () => {
    if (pref() === 'system') apply();
  });
}
