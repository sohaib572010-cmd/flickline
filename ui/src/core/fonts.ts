// Font catalog shared by every font picker: system + imported families with
// script coverage, recent/favorite lists (persisted locally) and @font-face
// rules so imported fonts preview in the UI exactly as they render.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import { t } from './i18n';
import type { FontInfo } from './ipc/backend';
import type { Command, SpanStyle, TextSpan, TextStyle } from './ipc/model';
import { patchAll } from './path';
import { project } from './store/project';
import { toast } from './store/ui';
import { forgetLayouts } from './scene';
import { run } from './actions';

export const GENERIC_FONTS: FontInfo[] = [
  { family: 'Sans', scripts: ['latin'], monospace: false, userFile: null, faces: 1 },
  { family: 'Serif', scripts: ['latin'], monospace: false, userFile: null, faces: 1 },
  { family: 'Monospace', scripts: ['latin'], monospace: true, userFile: null, faces: 1 },
];

/** Display order and labels of script filters. */
export const SCRIPTS: { id: string; label: string; sample: string }[] = [
  { id: 'arabic', label: 'العربية', sample: 'أبجد هوز حطي' },
  { id: 'latin', label: 'Latin', sample: 'Aa Bb Cc' },
  { id: 'cyrillic', label: 'Кириллица', sample: 'Аа Бб Вв' },
  { id: 'greek', label: 'Ελληνικά', sample: 'Αα Ββ Γγ' },
  { id: 'hebrew', label: 'עברית', sample: 'אבג דהו' },
  { id: 'devanagari', label: 'देवनागरी', sample: 'कखग' },
  { id: 'thai', label: 'ไทย', sample: 'กขค' },
  { id: 'cjk', label: '中文', sample: '中文字体' },
  { id: 'japanese', label: '日本語', sample: 'あいう' },
  { id: 'korean', label: '한국어', sample: '한국어' },
];

const [catalog, setCatalog] = createSignal<FontInfo[]>(GENERIC_FONTS);
const [loaded, setLoaded] = createSignal(false);
export { catalog as fontCatalog, loaded as fontsLoaded };

const LS_RECENT = 'flickline.fonts.recent';
const LS_FAV = 'flickline.fonts.favorites';
const readList = (k: string): string[] => {
  try {
    const v = JSON.parse(localStorage.getItem(k) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
};
const [recent, setRecent] = createSignal<string[]>(readList(LS_RECENT));
const [favorites, setFavorites] = createSignal<string[]>(readList(LS_FAV));
export { recent as recentFonts, favorites as favoriteFonts };

export function markRecent(family: string): void {
  const next = [family, ...recent().filter((f) => f !== family)].slice(0, 8);
  setRecent(next);
  localStorage.setItem(LS_RECENT, JSON.stringify(next));
}

export function toggleFavorite(family: string): void {
  const cur = favorites();
  const next = cur.includes(family) ? cur.filter((f) => f !== family) : [...cur, family].sort();
  setFavorites(next);
  localStorage.setItem(LS_FAV, JSON.stringify(next));
}

let styleEl: HTMLStyleElement | null = null;
/** Registers @font-face rules for imported and bundled fonts (WebKit only sees system fonts). */
function injectFaces(list: FontInfo[]): void {
  const rules = list
    .filter((f) => f.userFile || f.bundledFile)
    .map((f) => {
      const url = f.userFile
        ? api().fontUrl(f.userFile)
        : f.bundledFile
          ? api().fontUrl(`bundled/${f.bundledFile}`)
          : null;
      return url
        ? `@font-face{font-family:${JSON.stringify(f.family)};src:url(${JSON.stringify(url)});font-display:swap;}`
        : '';
    })
    .filter(Boolean)
    .join('\n');
  if (!styleEl) {
    styleEl = document.createElement('style');
    styleEl.dataset.flickline = 'user-fonts';
    document.head.appendChild(styleEl);
  }
  styleEl.textContent = rules;
}

function merge(list: FontInfo[]): FontInfo[] {
  const names = new Set(GENERIC_FONTS.map((f) => f.family));
  return [...GENERIC_FONTS, ...list.filter((f) => f.family && !names.has(f.family))];
}

let pending: Promise<void> | null = null;
/** Loads the catalog once (later calls share the first request). */
export function loadFonts(force = false): Promise<void> {
  if (pending && !force) return pending;
  pending = api()
    .fontCatalog()
    .then((list) => {
      const all = merge(list);
      injectFaces(all);
      setCatalog(all);
      forgetLayouts();
      setLoaded(true);
    })
    .catch(() => {
      setLoaded(true);
    });
  return pending;
}

export async function importFonts(): Promise<string[]> {
  try {
    const fams = await api().importFonts();
    if (fams.length) {
      await loadFonts(true);
      toast(
        fams.length === 1
          ? t('Imported font "{name}"', { name: fams[0] })
          : t('Imported {n} font families', { n: fams.length }),
      );
    }
    return fams;
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
    return [];
  }
}

export async function reloadFonts(): Promise<void> {
  try {
    const n = await api().reloadFonts();
    await loadFonts(true);
    toast(t('Fonts refreshed ({n} families)', { n }));
  } catch (e) {
    toast(String(e), 'error');
  }
}

/** Families the project uses that are not installed here. */
export function missingFonts(): string[] {
  if (!loaded()) return [];
  const have = new Set(catalog().map((f) => f.family));
  const used = new Set<string>();
  for (const c of Object.values(project.clips)) {
    if (c.kind.type !== 'text' && c.kind.type !== 'caption') continue;
    used.add(c.kind.style.fontFamily);
    for (const s of c.kind.spans) if (s.style.fontFamily) used.add(s.style.fontFamily);
  }
  return [...used].filter((f) => f && !have.has(f)).sort();
}

/** Uses another family wherever the project uses `from`, as one step. */
export async function replaceFont(from: string, to: string): Promise<void> {
  const commands = Object.values(project.clips).flatMap((c): Command[] => {
    if (c.kind.type !== 'text' && c.kind.type !== 'caption') return [];
    const style: TextStyle = c.kind.style;
    const spans: TextSpan[] = c.kind.spans;
    const swap = (s: SpanStyle): SpanStyle => (s.fontFamily === from ? { ...s, fontFamily: to } : s);
    if (style.fontFamily !== from && !spans.some((s) => s.style.fontFamily === from)) return [];
    const patch = {
      ...(style.fontFamily === from && { 'kind.style.fontFamily': to }),
      'kind.spans': spans.map((s) => ({ ...s, style: swap(s.style) })),
    };
    return [{ type: 'setClipProps', id: c.id, patch: patchAll(patch) }];
  });
  if (commands.length && (await run({ type: 'batch', label: 'Replace font', commands })))
    toast(t('{from} replaced by {to} in {n} clips', { from, to, n: commands.length }));
}

/** CSS font-family value for a family name. */
export function cssFamily(name: string): string {
  if (name === 'Sans' || name === '') return 'sans-serif';
  if (name === 'Serif') return 'serif';
  if (name === 'Monospace') return 'monospace';
  return `${JSON.stringify(name)}, sans-serif`;
}

/** Best sample text for a font (its first non-Latin script, else Latin). */
export function sampleFor(f: FontInfo): string {
  const s = SCRIPTS.find((x) => x.id !== 'latin' && f.scripts.includes(x.id)) ?? SCRIPTS[1];
  return s?.sample ?? 'Aa';
}

/** True when text contains right-to-left characters (Arabic, Hebrew, ...). */
export function hasRtl(text: string): boolean {
  return /[\u0590-\u08FF\uFB1D-\uFDFF\uFE70-\uFEFF]/.test(text);
}
