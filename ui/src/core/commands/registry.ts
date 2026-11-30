// Central command registry (PLAN §15): menus, toolbars, context menus and
// shortcuts all invoke commands by id.
import { createSignal } from 'solid-js';
import { chordOf, type Context, DEFAULT_KEYMAP, effectiveKeymap, normalizeChord } from './keymap';

export interface CommandDef {
  id: string;
  title: string;
  category: string;
  when?: Context;
  enabled?: () => boolean;
  run: () => void | Promise<void>;
}

const commands = new Map<string, CommandDef>();
const [overrides, setOverrides] = createSignal<Record<string, string[]>>({});
export { overrides };

export function registerCommands(defs: CommandDef[]): void {
  for (const d of defs) commands.set(d.id, d);
}

export const allCommands = (): CommandDef[] => [...commands.values()];
export const command = (id: string): CommandDef | undefined => commands.get(id);
export const contextOf = (id: string): Context => commands.get(id)?.when ?? 'global';

export function setKeymapOverrides(o: Record<string, string[]>): void {
  setOverrides(o);
}

export function keymap(): Record<string, string[]> {
  return effectiveKeymap(overrides());
}

/** First binding for display in tooltips/menus. */
export function shortcutLabel(id: string): string {
  return (keymap()[id] ?? DEFAULT_KEYMAP[id] ?? [])[0] ?? '';
}

export async function runCommand(id: string): Promise<void> {
  const c = commands.get(id);
  if (!c || (c.enabled && !c.enabled())) return;
  await c.run();
}

/**
 * Resolves a chord to a command id for the active contexts. `active` is
 * ordered from least to most specific: a binding in a later context wins
 * (e.g. Delete in the media bin removes media, not timeline clips). Among
 * bindings of one context, the first enabled command wins.
 */
export function resolve(chord: string, active: Context[]): string | null {
  const km = keymap();
  const norm = normalizeChord(chord);
  let best: string | null = null;
  let bestRank = -1;
  for (const [id, chords] of Object.entries(km)) {
    if (!chords.some((c) => normalizeChord(c) === norm)) continue;
    const rank = active.indexOf(contextOf(id));
    if (rank < 0 || rank <= bestRank) continue;
    const c = commands.get(id);
    if (c?.enabled && !c.enabled()) continue;
    best = id;
    bestRank = rank;
  }
  return best;
}

/** Global keydown handler. `contexts` returns the currently active contexts. */
export function installKeyHandler(contexts: () => Context[]): () => void {
  const onKey = (e: KeyboardEvent): void => {
    const target = e.target as HTMLElement | null;
    const typing =
      !!target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);
    const chord = chordOf(e);
    if (!chord) return;
    const active = contexts();
    if (typing && !chord.startsWith('Ctrl') && chord !== 'Esc') return;
    if (active.includes('dialog') && chord !== 'Esc' && !chord.startsWith('Ctrl')) return;
    const id = resolve(chord, active);
    if (!id) return;
    const c = commands.get(id);
    if (!c || (c.enabled && !c.enabled())) return;
    e.preventDefault();
    void c.run();
  };
  window.addEventListener('keydown', onKey);
  return () => window.removeEventListener('keydown', onKey);
}
