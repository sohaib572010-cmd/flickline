// The one text being edited. The canvas editor and the inspector's text field
// are two views of it: they share the text, its spans and the selection.
import { batch, createSignal } from 'solid-js';
import { pause, run, seek } from './actions';
import type { Clip, SpanStyle, TextSpan, TextStyle } from './ipc/model';
import { beginLive, liveObject, liveValue, mergeSteps, type LiveStep } from './live';
import { targets } from './props';
import { playhead, playing } from './store/playback';
import { project } from './store/project';
import { select, setUi, ui } from './store/ui';
import { changeOf, clearSpanFields, hasRange, input, range, rangeValue, scalarLen, styleRange } from './textEditModel';
import type { TextState } from './textEditModel';
import type { CaretPos } from './textLayout';
import { patchAll } from './path';
import { t } from './i18n';
import { startTyping } from './typing';

export type SpanToggle = 'bold' | 'italic' | 'underline' | 'strikethrough';

export interface TextSession {
  readonly clip: string;
  /** Shown on the canvas with caret and selection. */
  canvas: () => boolean;
  setCanvas: (on: boolean) => void;
  /** Text and spans as shown now, and the selection. */
  state: () => TextState;
  caret: () => CaretPos;
  /** The text field changed. */
  type: (text: string, anchor: number, head: number) => void;
  select: (anchor: number, head: number, up?: boolean) => void;
  composing: () => boolean;
  setComposing: (on: boolean) => void;
  /** Ends the current undo step; editing goes on. */
  flush: () => void;
}

const [session, setSession] = createSignal<TextSession | null>(null);
export { session as textSession };

export const isTextClip = (c: Clip | undefined): c is Clip => c?.kind.type === 'text' || c?.kind.type === 'caption';
export const contentPath = (c: Clip): string => (c.kind.type === 'caption' ? 'kind.text' : 'kind.content');
export const contentOf = (c: Clip): string => liveValue<string>(c, contentPath(c)) ?? '';
export const spansOf = (c: Clip): TextSpan[] => liveValue<TextSpan[]>(c, 'kind.spans') ?? [];
export const styleOf = (c: Clip): TextStyle => liveObject<TextStyle>(c, 'kind.style');

export interface OpenOptions {
  canvas?: boolean;
  /** `all` selects everything; a number puts the caret there. Default: the end. */
  at?: 'all' | number;
  /** The clip was just added: leaving it empty removes it again. */
  created?: boolean;
}

let finish: (() => void) | null = null;

/** Starts editing the text of a clip (and shows it). */
export function openText(id: string, o: OpenOptions = {}): void {
  const clip = project.clips[id];
  if (!isTextClip(clip) || project.tracks[clip.trackId]?.locked) return;
  const cur = session();
  if (cur?.clip === id) {
    if (o.canvas) cur.setCanvas(true);
    return;
  }
  closeText();
  if (playing()) pause();
  if (o.canvas) {
    if (ui.sourcePreviewId) setUi('sourcePreviewId', null);
    const t = playhead();
    if (t < clip.start || t >= clip.start + clip.duration) seek(clip.start);
  }
  if (ui.selection.length !== 1 || ui.selection[0] !== id) select([id]);

  const path = contentPath(clip);
  const live = (): Clip => project.clips[id] ?? clip;
  const before = contentOf(clip);
  const typing = startTyping(id, path);
  const [canvas, setCanvas] = createSignal(!!o.canvas);
  const [composing, setComposing] = createSignal(false);
  const first = o.at === 'all' ? 0 : (o.at ?? before.length);
  const [sel, setSel] = createSignal<{ anchor: number; head: number; up?: boolean }>({
    anchor: first,
    head: o.at === 'all' ? before.length : first,
  });
  let last = before;
  const state = (): TextState => {
    const c = live();
    const text = contentOf(c);
    const s = sel();
    const n = text.length;
    return { text, spans: spansOf(c), anchor: Math.min(s.anchor, n), head: Math.min(s.head, n) };
  };
  finish = () => {
    typing.finish();
    const text = contentOf(live());
    if (!project.clips[id] || text.trim()) return;
    // An empty text cannot be seen or clicked again.
    if (o.created) void run({ type: 'deleteClips', ids: [id], ripple: false });
    else if (before.trim()) void run({ type: 'setClipProps', id, patch: patchAll({ [path]: before }) });
  };
  setSession({
    clip: id,
    canvas,
    setCanvas,
    state: () => {
      const s = state();
      // Undo or find & replace changed the text: the caret goes to the change.
      if (s.text !== last) {
        const ch = changeOf(last, s.text);
        const at = ch.at + ch.inserted;
        last = s.text;
        queueMicrotask(() => setSel({ anchor: at, head: at }));
        return { ...s, anchor: at, head: at };
      }
      return s;
    },
    caret: () => {
      const s = sel();
      const p = { offset: Math.min(s.head, contentOf(live()).length) };
      return s.up ? { ...p, up: true } : p;
    },
    type: (text, anchor, head) => {
      const s = state();
      const next = input(s, text, anchor, head);
      last = text;
      batch(() => {
        typing.input(text, head, next.spans === s.spans ? {} : { 'kind.spans': next.spans });
        setSel({ anchor, head });
      });
    },
    select: (anchor, head, up) => {
      const s = sel();
      if (s.anchor !== anchor || s.head !== head || !!s.up !== !!up)
        setSel(up ? { anchor, head, up } : { anchor, head });
    },
    composing,
    setComposing: (on) => {
      setComposing(on);
      typing.composing(on);
    },
    flush: () => typing.flush(),
  });
}

/** Ends editing and keeps the text. */
export function closeText(): void {
  const f = finish;
  finish = null;
  if (!session()) return;
  setSession(null);
  f?.();
}

/** The session of this clip, if it has a selected range. */
function rangeOf(c: Clip): { s: TextState; a: number; b: number } | null {
  const cur = session();
  if (cur?.clip !== c.id) return null;
  const s = cur.state();
  if (!hasRange(s)) return null;
  const [a, b] = range(s);
  return { s, a, b };
}

/** Span fields and the style fields they stand in for. */
const FIELD: Partial<Record<keyof SpanStyle, keyof TextStyle>> = {
  color: 'color',
  fontFamily: 'fontFamily',
  bold: 'bold',
  italic: 'italic',
  underline: 'underline',
  strikethrough: 'strikethrough',
};

/**
 * Sets a letter style: on the selected characters, or on the whole text (then
 * characters that differed follow it).
 */
export function letterStep<K extends keyof SpanStyle>(c: Clip, key: K, value: SpanStyle[K]): LiveStep {
  const r = rangeOf(c);
  const values: Record<string, unknown> = {};
  if (r) values['kind.spans'] = styleRange(r.s, r.a, r.b, { [key]: value });
  else {
    const field = FIELD[key];
    if (field) values[`kind.style.${field}`] = value;
    const spans = spansOf(c);
    if (spans.length) values['kind.spans'] = clearSpanFields(scalarLen(contentOf(c)), spans, [key]);
  }
  return {
    commands: [{ type: 'setClipProps', id: c.id, patch: patchAll(values) }],
    overrides: { [c.id]: values },
  };
}

/** The letter style at the selection; `undefined` when it is mixed. */
export function letterValue<K extends keyof SpanStyle>(c: Clip, key: K): NonNullable<SpanStyle[K]> | undefined {
  const field = FIELD[key];
  const base = (field ? liveValue(c, `kind.style.${field}`) : key === 'fontScale' ? 1 : undefined) as NonNullable<
    SpanStyle[K]
  >;
  const r = rangeOf(c);
  return r ? rangeValue(r.s, r.a, r.b, key, base) : base;
}

/** Commits a single style change. */
export function applyStep(label: string, s: LiveStep): void {
  const e = beginLive(label);
  e.update(s.commands, { overrides: s.overrides ?? {} });
  void e.commit();
}

/** `letterStep` for every selected text (or the selected letters of the edited one). */
export function letterStepAll<K extends keyof SpanStyle>(c: Clip, key: K, value: SpanStyle[K]): LiveStep {
  if (rangeOf(c)) return letterStep(c, key, value);
  return mergeSteps(...targets(c, 'kind.style').map((x) => letterStep(x, key, value)));
}

export function toggleLetters(c: Clip, key: SpanToggle): void {
  applyStep(t('Text style'), letterStepAll(c, key, letterValue(c, key) !== true));
}

/** Whether style rows act on selected letters only. */
export const hasLetters = (c: Clip): boolean => !!rangeOf(c);

/** The look of `from` on `style`: font, size, alignment and layout stay (`TextStyle::with_look_of`). */
export function lookOf(style: TextStyle, from: TextStyle): TextStyle {
  const { fontFamily, fontSize, align, valign, letterSpacing, lineSpacing, wrapWidth, boxHeight } = style;
  const { direction, orientation, curve } = style;
  return {
    ...from,
    ...{ fontFamily, fontSize, align, valign, letterSpacing, lineSpacing, wrapWidth, boxHeight },
    ...{ direction, orientation, curve, case: style.case },
  };
}
