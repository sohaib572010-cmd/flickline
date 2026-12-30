import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_KEYMAP, chordOf, findConflicts, normalizeChord } from '../src/core/commands/keymap';
import {
  contextOf,
  installKeyHandler,
  registerCommands,
  resolve,
  setKeymapOverrides,
} from '../src/core/commands/registry';
import { activeContexts } from '../src/core/commands/contexts';
import { setUi } from '../src/core/store/ui';
import { isAbsolutePath } from '../src/core/util';

const ev = (key: string, code: string, mods: Partial<KeyboardEvent> = {}): KeyboardEvent =>
  ({ key, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods }) as KeyboardEvent;

describe('keymap', () => {
  it('normalizes chords and events', () => {
    expect(normalizeChord('shift+ctrl+b')).toBe('Ctrl+Shift+B');
    expect(normalizeChord('alt+shift+z')).toBe('Alt+Shift+Z');
    expect(chordOf(ev('B', 'KeyB', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl+Shift+B');
    expect(chordOf(ev(' ', 'Space'))).toBe('Space');
    expect(chordOf(ev('+', 'Equal', { ctrlKey: true, shiftKey: true }))).toBe('Ctrl+Shift+=');
    expect(chordOf(ev('Control', 'ControlLeft', { ctrlKey: true }))).toBe('');
  });
  it('defaults follow PLAN §18', () => {
    expect(DEFAULT_KEYMAP['clip.split']).toEqual(['Ctrl+B']);
    expect(DEFAULT_KEYMAP['edit.copyAttributes']).toEqual(['Ctrl+Shift+C']);
    expect(DEFAULT_KEYMAP['clip.compound']).toEqual(['Alt+G']);
    expect(DEFAULT_KEYMAP['clip.toggleEnabled']).toEqual(['V']);
    expect(DEFAULT_KEYMAP['clip.volumeDown']).toEqual(['Ctrl+Alt+,']);
    expect(DEFAULT_KEYMAP['clip.freeze']).toEqual([]);
  });
  it('detects conflicts only in overlapping contexts', () => {
    const ctx = (id: string): 'global' | 'timeline' | 'keyframe' =>
      id.startsWith('kf') ? 'keyframe' : id.startsWith('g') ? 'global' : 'timeline';
    expect(findConflicts({ a: ['Delete'], kf: ['Delete'] }, ctx)).toHaveLength(0);
    expect(findConflicts({ a: ['Ctrl+B'], b: ['ctrl+b'] }, ctx)).toHaveLength(1);
    expect(findConflicts({ a: ['X'], g: ['X'] }, ctx)).toHaveLength(1);
  });
  it('resolves by context with global fallback and user overrides', () => {
    registerCommands([
      { id: 'clip.delete', title: 'Delete', category: 'E', when: 'timeline', run: () => undefined },
      { id: 'keyframe.delete', title: 'Delete kf', category: 'K', when: 'keyframe', run: () => undefined },
      { id: 'clip.split', title: 'Split', category: 'E', when: 'timeline', run: () => undefined },
    ]);
    expect(resolve('Delete', ['global', 'timeline'])).toBe('clip.delete');
    expect(resolve('Delete', ['global', 'keyframe'])).toBe('keyframe.delete');
    setKeymapOverrides({ 'clip.split': ['Ctrl+K'] });
    expect(resolve('Ctrl+K', ['global', 'timeline'])).toBe('clip.split');
    expect(resolve('Ctrl+B', ['global', 'timeline'])).toBeNull();
    setKeymapOverrides({});
    expect(contextOf('clip.split')).toBe('timeline');
  });
  it('default keymap has no conflicts', () => {
    const ctxOf = (id: string): 'global' | 'timeline' | 'keyframe' | 'media' =>
      id === 'keyframe.delete'
        ? 'keyframe'
        : id.startsWith('media.')
          ? 'media'
          : id.startsWith('clip.') ||
              id.startsWith('timeline.') ||
              id.startsWith('select.') ||
              id.startsWith('tool.') ||
              id.startsWith('marker.') ||
              [
                'play.prevFrame',
                'play.nextFrame',
                'play.back5',
                'play.forward5',
                'play.prevEdit',
                'play.nextEdit',
                'edit.cut',
                'edit.copy',
                'edit.paste',
                'edit.duplicate',
                'edit.selectAll',
                'text.edit',
              ].includes(id)
            ? 'timeline'
            : 'global';
    expect(findConflicts(DEFAULT_KEYMAP, ctxOf)).toEqual([]);
  });
});

describe('shortcut focus rules', () => {
  const del = vi.fn();
  const save = vi.fn();
  const next = vi.fn();
  beforeEach(() => {
    registerCommands([
      { id: 'clip.delete', title: 'Delete', category: 'E', when: 'timeline', run: del },
      { id: 'file.save', title: 'Save', category: 'F', run: save },
      { id: 'play.nextFrame', title: 'Next', category: 'P', when: 'timeline', run: next },
      { id: 'edit.undo', title: 'Undo', category: 'E', run: del },
    ]);
  });
  const press = (el: Element, key: string, code: string, init: KeyboardEventInit = {}): void => {
    el.dispatchEvent(new KeyboardEvent('keydown', { key, code, bubbles: true, cancelable: true, ...init }));
  };
  let un = (): void => undefined;
  afterEach(() => {
    un();
    document.body.innerHTML = '';
    vi.clearAllMocks();
  });

  it('timeline commands work while the inspector has the focus', () => {
    un = installKeyHandler(activeContexts);
    setUi({ view: 'editor', focus: 'inspector' });
    document.body.innerHTML = '<button id="b"></button>';
    press(document.getElementById('b') as Element, 'Delete', 'Delete');
    expect(del).toHaveBeenCalledTimes(1);
  });

  it('a text field keeps its own keys but global Ctrl shortcuts still work', () => {
    un = installKeyHandler(activeContexts);
    setUi({ view: 'editor', focus: 'inspector' });
    document.body.innerHTML = '<input id="t"><input id="r" type="range">';
    const t = document.getElementById('t') as Element;
    press(t, 'Delete', 'Delete');
    press(t, 'z', 'KeyZ', { ctrlKey: true });
    expect(del).not.toHaveBeenCalled();
    press(t, 's', 'KeyS', { ctrlKey: true });
    expect(save).toHaveBeenCalledTimes(1);
    const r = document.getElementById('r') as Element;
    press(r, 'ArrowRight', 'ArrowRight');
    expect(next).not.toHaveBeenCalled();
    press(r, 'Delete', 'Delete');
    expect(del).toHaveBeenCalledTimes(1);
  });

  it('nothing behind an open dialog is edited', () => {
    un = installKeyHandler(activeContexts);
    setUi({ view: 'editor', focus: 'timeline' });
    document.body.innerHTML = '<div role="dialog" aria-modal="true"><button id="b"></button></div>';
    const b = document.getElementById('b') as Element;
    press(b, 'z', 'KeyZ', { ctrlKey: true });
    press(b, 'Delete', 'Delete');
    expect(del).not.toHaveBeenCalled();
    press(b, 's', 'KeyS', { ctrlKey: true });
    expect(save).toHaveBeenCalledTimes(1);
  });

  it('no timeline commands on the home screen or under a dialog', () => {
    setUi({ view: 'home' });
    expect(activeContexts()).toEqual(['global']);
    setUi({ view: 'editor', focus: 'timeline', dialog: 'about' });
    expect(activeContexts()).toContain('dialog');
    setUi('dialog', null);
  });

  it('recognises absolute paths of both systems', () => {
    for (const p of ['/a/b.mp4', 'C:\\a.mp4', 'd:/x', '\\\\srv\\x']) expect(isAbsolutePath(p)).toBe(true);
    for (const p of ['https://x/y', 'a/b', 'file:///x', '']) expect(isAbsolutePath(p)).toBe(false);
  });
});
