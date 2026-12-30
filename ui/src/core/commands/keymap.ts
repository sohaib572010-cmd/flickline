// Keymap: chord normalization, default bindings (PLAN §18), conflict detection.
import { capitalize } from '../util';

export type Context = 'global' | 'timeline' | 'player' | 'textEditing' | 'dialog' | 'keyframe' | 'media';

const KEY_NAMES: Record<string, string> = {
  ' ': 'Space',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  Escape: 'Esc',
  Del: 'Delete',
  '+': '=',
  '~': '`',
  '<': ',',
  '>': '.',
  '?': '/',
  '{': '[',
  '}': ']',
};

/** Canonical key name for a KeyboardEvent (layout-independent where possible). */
export function keyName(e: Pick<KeyboardEvent, 'key' | 'code'>): string {
  if (/^Key[A-Z]$/.test(e.code)) return e.code.slice(3);
  if (/^Digit[0-9]$/.test(e.code)) return e.code.slice(5);
  if (e.code === 'Equal') return '=';
  if (e.code === 'Minus') return '-';
  if (e.code === 'Comma') return ',';
  if (e.code === 'Period') return '.';
  if (e.code === 'Slash') return '/';
  if (e.code === 'Backquote') return '`';
  if (e.code === 'BracketLeft') return '[';
  if (e.code === 'BracketRight') return ']';
  const k = KEY_NAMES[e.key] ?? e.key;
  return k.length === 1 ? k.toUpperCase() : k;
}

export function chordOf(
  e: Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>,
): string {
  const k = keyName(e);
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(k)) return '';
  const mods = [e.ctrlKey || e.metaKey ? 'Ctrl' : '', e.altKey ? 'Alt' : '', e.shiftKey ? 'Shift' : ''].filter(Boolean);
  return [...mods, k].join('+');
}

/** Normalizes user-written chords ("shift+ctrl+b" -> "Ctrl+Shift+B"). */
export function normalizeChord(s: string): string {
  const parts = s
    .split('+')
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return '';
  const last = parts[parts.length - 1] ?? '';
  const mods = new Set(parts.slice(0, -1).map((m) => m.toLowerCase()));
  const key = KEY_NAMES[last] ?? (last.length === 1 ? last.toUpperCase() : capitalize(last));
  return [
    mods.has('ctrl') || mods.has('cmd') || mods.has('mod') ? 'Ctrl' : '',
    mods.has('alt') ? 'Alt' : '',
    mods.has('shift') ? 'Shift' : '',
    key,
  ]
    .filter(Boolean)
    .join('+');
}

/** Default keymap (PLAN §18). */
export const DEFAULT_KEYMAP: Record<string, string[]> = {
  'file.new': ['Ctrl+N'],
  'file.import': ['Ctrl+I'],
  'file.save': ['Ctrl+S'],
  'file.export': ['Ctrl+E'],
  'edit.undo': ['Ctrl+Z'],
  'edit.redo': ['Ctrl+Shift+Z', 'Ctrl+Y'],
  'edit.cut': ['Ctrl+X'],
  'edit.copy': ['Ctrl+C'],
  'edit.paste': ['Ctrl+V'],
  'edit.duplicate': ['Ctrl+D'],
  'edit.selectAll': ['Ctrl+A'],
  'edit.deselect': ['Esc', 'Alt+X'],
  'edit.copyAttributes': ['Ctrl+Shift+C'],
  'edit.pasteAttributes': ['Ctrl+Shift+V'],
  'edit.pasteAttributesDialog': ['Ctrl+Alt+V'],
  'edit.removeAttributes': ['Ctrl+Alt+X'],
  'app.palette': ['Ctrl+K', 'Ctrl+Shift+P'],
  'app.settings': ['Ctrl+,'],
  'app.shortcuts': ['Ctrl+/'],
  'app.home': ['Ctrl+Alt+Q'],
  'app.quit': ['Ctrl+Q'],
  'play.toggle': ['Space'],
  'play.range': ['Shift+Space'],
  'play.reverse': ['J'],
  'play.stop': ['K'],
  'play.forward': ['L'],
  'play.prevFrame': ['Left'],
  'play.nextFrame': ['Right'],
  'play.back5': ['Shift+Left'],
  'play.forward5': ['Shift+Right'],
  'play.prevEdit': ['Up'],
  'play.nextEdit': ['Down'],
  'play.start': ['Home'],
  'play.end': ['End'],
  'play.setIn': ['I'],
  'play.setOut': ['O'],
  'play.clearRange': [],
  'player.fullscreen': ['Ctrl+Shift+F'],
  'player.fit': ['Alt+Shift+Z'],
  'clip.split': ['Ctrl+B'],
  'clip.splitAll': ['Ctrl+Shift+B'],
  'clip.deleteLeft': ['Q'],
  'clip.deleteRight': ['W'],
  'clip.delete': ['Delete', 'Backspace'],
  'media.delete': ['Delete', 'Backspace'],
  'media.selectAll': ['Ctrl+A'],
  'media.add': ['Enter'],
  'media.preview': [],
  'source.insert': [','],
  'source.overwrite': ['.'],
  'source.append': ['Shift+E'],
  'source.subclip': [],
  'clip.rippleDelete': ['Shift+Delete'],
  'tool.select': ['A'],
  'tool.split': ['B'],
  'tool.ripple': ['R'],
  'tool.roll': ['T'],
  'tool.slip': ['Y'],
  'tool.slide': ['U'],
  'tool.hand': ['H'],
  'clip.rename': ['F2'],
  'clip.fitRange': [],
  'range.lift': [';'],
  'range.extract': ["'"],
  'clip.toggleEnabled': ['V'],
  'clip.group': ['Ctrl+G'],
  'clip.ungroup': ['Ctrl+Shift+G'],
  'clip.compound': ['Alt+G'],
  'clip.explode': ['Alt+Shift+G'],
  'clip.openCompound': [],
  'clip.intoCompound': [],
  'timeline.up': ['Alt+Home'],
  'clip.separateAudio': ['Ctrl+Shift+S'],
  'clip.freeze': [],
  'clip.defaultTransition': ['Ctrl+Shift+D'],
  'render.range': [],
  'render.clear': [],
  'view.compare': ['Alt+C'],
  'view.playerWindow': [],
  'view.saveWorkspace': [],
  'grade.copy': [],
  'grade.paste': [],
  'clip.reverse': [],
  'clip.mirror': [],
  'clip.rotate': [],
  'clip.crop': [],
  'clip.speedPanel': ['Ctrl+R'],
  'clip.curveSpeed': ['Shift+B'],
  'clip.volumeUp': ['Ctrl+Alt+.'],
  'clip.volumeDown': ['Ctrl+Alt+,'],
  'clip.selectNext': ['Ctrl+Right'],
  'clip.selectPrev': ['Ctrl+Left'],
  'clip.selectAbove': ['Ctrl+Up'],
  'clip.selectBelow': ['Ctrl+Down'],
  'clip.nudgeLeft': ['Alt+Left'],
  'clip.nudgeRight': ['Alt+Right'],
  'clip.trackUp': ['Alt+Up'],
  'clip.trackDown': ['Alt+Down'],
  'select.left': ['['],
  'select.right': [']'],
  'select.underPlayhead': ['Shift+X'],
  'text.add': ['Ctrl+T'],
  'text.edit': ['Enter'],
  'caption.add': ['Ctrl+Shift+T'],
  'clip.forward': ['Ctrl+]'],
  'clip.backward': ['Ctrl+['],
  'timeline.magnet': ['P'],
  'timeline.snap': ['N'],
  'timeline.linkage': ['`'],
  'timeline.axis': ['S'],
  'timeline.zoomIn': ['Ctrl+='],
  'timeline.zoomOut': ['Ctrl+-'],
  'timeline.fit': ['Shift+Z'],
  'timeline.zoomSelection': ['Shift+F'],
  'marker.add': ['M'],
  'marker.addEdit': ['Alt+M'],
  'marker.addClip': ['Ctrl+M'],
  'marker.next': ['Shift+M'],
  'marker.prev': ['Alt+Shift+M'],
  'marker.list': [],
  'multicam.view': ['Alt+Shift+V'],
  'multicam.angle1': ['1'],
  'multicam.angle2': ['2'],
  'multicam.angle3': ['3'],
  'multicam.angle4': ['4'],
  'multicam.angle5': ['5'],
  'multicam.angle6': ['6'],
  'multicam.angle7': ['7'],
  'multicam.angle8': ['8'],
  'multicam.angle9': ['9'],
  'keyframe.panel': ['Alt+K'],
  'keyframe.add': ['Shift+='],
  'keyframe.prev': ['Alt+J'],
  'keyframe.next': ['Alt+L'],
  'keyframe.delete': ['Delete', 'Backspace'],
  'keyframe.nudgeLeft': ['Alt+,'],
  'keyframe.nudgeRight': ['Alt+.'],
  'debug.overlay': ['Ctrl+Alt+Shift+D'],
};

/** Contexts overlap if equal or either is global. */
export function contextsOverlap(a: Context, b: Context): boolean {
  return a === b || a === 'global' || b === 'global';
}

export interface Conflict {
  chord: string;
  commands: [string, string];
}

/** Finds duplicate bindings within overlapping contexts. */
export function findConflicts(map: Record<string, string[]>, contextOf: (id: string) => Context): Conflict[] {
  const out: Conflict[] = [];
  const seen = new Map<string, string[]>();
  for (const [id, chords] of Object.entries(map)) {
    for (const raw of chords) {
      const c = normalizeChord(raw);
      for (const other of seen.get(c) ?? []) {
        if (contextsOverlap(contextOf(id), contextOf(other))) out.push({ chord: c, commands: [other, id] });
      }
      seen.set(c, [...(seen.get(c) ?? []), id]);
    }
  }
  return out;
}

/** Merges user overrides over defaults. */
export function effectiveKeymap(overrides: Record<string, string[]>): Record<string, string[]> {
  return { ...DEFAULT_KEYMAP, ...overrides };
}

/** Alternative presets offered in the shortcuts dialog. */
export const KEYMAP_PRESETS: Record<string, Record<string, string[]>> = {
  'Flickline default': {},
  'Premiere-like': {
    'app.palette': ['Ctrl+Shift+P'],
    'clip.split': ['Ctrl+K'],
    'clip.splitAll': ['Ctrl+Shift+K'],
    'clip.rippleDelete': ['Shift+Delete', 'Alt+Backspace'],
    'tool.split': ['C'],
    'marker.add': ['M'],
  },
  'Final Cut-like': {
    'clip.split': ['Ctrl+B'],
    'tool.split': ['B'],
    'timeline.snap': ['N'],
    'timeline.fit': ['Shift+Z'],
    'clip.toggleEnabled': ['V'],
    'play.setIn': ['I'],
    'play.setOut': ['O'],
  },
};
