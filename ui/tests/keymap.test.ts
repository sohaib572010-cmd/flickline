import { describe, expect, it } from 'vitest';
import { DEFAULT_KEYMAP, chordOf, findConflicts, normalizeChord } from '../src/core/commands/keymap';
import { registerCommands, resolve, setKeymapOverrides, contextOf } from '../src/core/commands/registry';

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
              ].includes(id)
            ? 'timeline'
            : 'global';
    expect(findConflicts(DEFAULT_KEYMAP, ctxOf)).toEqual([]);
  });
});
