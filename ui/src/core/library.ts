// The user's own library: presets, favourites, recently used items and names
// of imported stickers. Shared by all projects, stored by the backend.
import { createStore, produce, reconcile, unwrap } from 'solid-js/store';
import { api } from './ipc';
import type { ClipKind } from './ipc/model';
import { project } from './store/project';
import { uuidv7 } from './util';

/**
 * `look`: everything about a clip; `text`: a text style; `grade`: colour and
 * filter; `effects`: an effect stack; `template`: several clips.
 */
export type LibKind = 'look' | 'text' | 'grade' | 'effects' | 'template';

export interface LibPreset {
  id: string;
  name: string;
  kind: LibKind;
  folder?: string | undefined;
  /** `Copied` for templates, otherwise (parts of) a `ClipKind`. */
  data: unknown;
  /** Small picture, as a data URL. */
  thumb?: string | undefined;
}

interface StickerNote {
  name?: string | undefined;
  folder?: string | undefined;
}

export interface Workspace {
  id: string;
  name: string;
  data: unknown;
}

interface Library {
  favourites: string[];
  /** Newest first. */
  recent: string[];
  presets: LibPreset[];
  stickers: Record<string, StickerNote>;
  workspaces: Workspace[];
  /** Small choices of the panels, such as how the media bin is sorted. */
  prefs: Record<string, string>;
}

const EMPTY: Library = { favourites: [], recent: [], presets: [], stickers: {}, workspaces: [], prefs: {} };
const RECENT = 48;

const [library, setLibrary] = createStore<Library>(structuredClone(EMPTY));
export { library };

let timer: ReturnType<typeof setTimeout> | undefined;
let loaded = false;

export async function loadLibrary(): Promise<void> {
  try {
    const v = (await api().library()) as Partial<Library> | null;
    setLibrary(reconcile({ ...structuredClone(EMPTY), ...(v ?? {}) }));
    loaded = true;
  } catch {
    /* start with an empty one, but never overwrite what could not be read */
  }
}

function save(): void {
  clearTimeout(timer);
  timer = setTimeout(() => void flushLibrary(), 400);
}

export async function flushLibrary(): Promise<void> {
  clearTimeout(timer);
  timer = undefined;
  if (loaded) await api().setLibrary(unwrap(library));
}

const change = (f: (l: Library) => void): void => {
  setLibrary(produce(f));
  save();
};

// ---------------------------------------------------------------- items

/** Key of an item of the panels: its kind and id. */
export const keyOf = (kind: string, id: string): string => `${kind}:${id}`;
export const isFavourite = (key: string): boolean => library.favourites.includes(key);

export const toggleFavourite = (key: string): void =>
  change((l) => {
    l.favourites = l.favourites.includes(key) ? l.favourites.filter((k) => k !== key) : [key, ...l.favourites];
  });

export function noteUsed(key: string): void {
  if (library.recent[0] === key) return;
  change((l) => {
    l.recent = [key, ...l.recent.filter((k) => k !== key)].slice(0, RECENT);
  });
}

export const pref = (key: string, def: string): string => library.prefs[key] ?? def;
export const setPref = (key: string, value: string): void => change((l) => void (l.prefs[key] = value));

export const noteSticker = (id: string, note: StickerNote): void =>
  change((l) => void (l.stickers[id] = { ...l.stickers[id], ...note }));

export const forgetItem = (key: string): void =>
  change((l) => {
    l.favourites = l.favourites.filter((k) => k !== key);
    l.recent = l.recent.filter((k) => k !== key);
  });

export const setWorkspaces = (list: Workspace[]): void => change((l) => void (l.workspaces = list));

// ---------------------------------------------------------------- presets

export function addPreset(p: Omit<LibPreset, 'id'>): string {
  const id = uuidv7();
  change((l) => l.presets.unshift({ ...p, id }));
  return id;
}

export const patchPreset = (id: string, patch: Partial<LibPreset>): void =>
  change((l) => {
    const p = l.presets.find((x) => x.id === id);
    if (p) Object.assign(p, patch);
  });

export function removePreset(id: string): void {
  change((l) => void (l.presets = l.presets.filter((p) => p.id !== id)));
  forgetItem(keyOf('preset', id));
}

const KINDS: readonly LibKind[] = ['look', 'text', 'grade', 'effects', 'template'];

/** Adds presets of a file; returns how many were usable. */
export function importPresets(list: unknown): number {
  if (!Array.isArray(list)) return 0;
  const good = (list as Partial<LibPreset>[]).filter(
    (p) =>
      typeof p === 'object' &&
      typeof p.name === 'string' &&
      KINDS.includes(p.kind as LibKind) &&
      !!p.data &&
      typeof p.data === 'object',
  ) as LibPreset[];
  change((l) => l.presets.unshift(...good.map((p) => ({ ...p, id: uuidv7() }))));
  return good.length;
}

/** Presets that older versions kept inside the project. */
export const projectPresets = (): LibPreset[] =>
  project.presets.map((p) => {
    const data = p.data as ClipKind;
    const kind: LibKind =
      data.type === 'text' ? 'text' : p.kind === 'adjustment' && data.type === 'media' ? 'grade' : 'look';
    return { id: p.id, name: p.name, kind, data };
  });

export const presetById = (id: string): LibPreset | undefined =>
  library.presets.find((p) => p.id === id) ?? projectPresets().find((p) => p.id === id);

/** The transition of the keyboard shortcut. */
export const defaultTransition = (): string => pref('defaultTransition', 'tr.mix');
export const setDefaultTransition = (id: string): void => setPref('defaultTransition', id);
