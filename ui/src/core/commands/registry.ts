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

/** Input types that take typed text (a range or checkbox does not). */
const TEXT_INPUTS = new Set(['text', 'search', 'number', 'email', 'url', 'password', 'tel', '']);

/** Whether typing goes into this element. */
export function isTextField(el: Element | null): boolean {
  if (!el) return false;
  if (el.tagName === 'TEXTAREA' || (el as HTMLElement).isContentEditable) return true;
  return el.tagName === 'INPUT' && TEXT_INPUTS.has((el.getAttribute('type') ?? '').toLowerCase());
}

/** Chords a text field handles itself: clipboard, undo, selection, word movement. */
const FIELD_CHORDS = /^Ctrl\+(Shift\+)?(A|C|V|X|Z|Y|Left|Right|Up|Down|Home|End|Backspace|Delete)$/;
/** Keys that operate a focused slider, list or tab. */
const WIDGET_KEYS = /^(Shift\+|Ctrl\+)?(Left|Right|Up|Down|Home|End|PageUp|PageDown)$/;
const WIDGET =
  'input[type=range], select, [role=slider], [role=listbox], [role=menu], [role=tablist], [role=spinbutton]';

/** Global keydown handler. `contexts` returns the currently active contexts. */
export function installKeyHandler(contexts: () => Context[]): () => void {
  const onKey = (e: KeyboardEvent): void => {
    if (e.defaultPrevented || e.isComposing) return;
    const target = e.target instanceof Element ? e.target : null;
    const chord = chordOf(e);
    if (!chord) return;
    let active = contexts();
    if (isTextField(target)) {
      if (chord !== 'Esc' && (!chord.startsWith('Ctrl') || FIELD_CHORDS.test(chord))) return;
      // Ctrl+S, Ctrl+E… still work; clip commands never fire from a text field.
      if (chord !== 'Esc') active = active.filter((c) => c === 'global' || c === 'dialog');
    } else if (WIDGET_KEYS.test(chord) && target?.closest(WIDGET)) return;
    // Enter presses the focused button.
    if (chord === 'Enter' && target?.closest('button, a[href]')) return;
    const id = resolve(chord, active);
    if (!id) return;
    // Nothing behind an open dialog is edited.
    if (active.includes('dialog') && chord !== 'Esc' && id !== 'file.save') return;
    const c = commands.get(id);
    if (!c || (c.enabled && !c.enabled())) return;
    e.preventDefault();
    void c.run();
  };
  window.addEventListener('keydown', onKey);
  return () => window.removeEventListener('keydown', onKey);
}
