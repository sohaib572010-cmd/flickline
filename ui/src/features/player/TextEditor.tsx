// Writing on the canvas. The engine draws the text; this adds the caret, the
// selection and an invisible text field that owns focus, input methods and the
// clipboard. The field sits at the caret, so candidate windows open there.
import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, type JSX } from 'solid-js';
import type { Vec2 } from '../../core/ipc/model';
import { redo, undo } from '../../core/actions';
import { dragPointer } from '../../core/pointer';
import { shownV } from '../../core/props';
import { canvasShort, fromText, layerOf, layoutOf, toLocal, toText, type SceneLayer } from '../../core/scene';
import { playing } from '../../core/store/playback';
import { project } from '../../core/store/project';
import { ui } from '../../core/store/ui';
import { changeOf, lineAt, range, stepFrom, toScalar, wordAt, hasRange } from '../../core/textEditModel';
import {
  caretAt,
  hitText,
  lineEnd,
  lineOf,
  lineStart,
  moveLine,
  selectionRects,
  unwarpPoint,
  warpPoint,
  warpRect,
  type CaretPos,
  type SelRect,
  type TextLayout,
} from '../../core/textLayout';
import { closeText, contentOf, isTextClip, spansOf, styleOf, textSession, toggleLetters } from '../../core/textSession';
import { t } from '../../core/i18n';
import { toCanvas, toStage, zoomOf, type StageCtx } from './stage';

const SCALE = 'kind.visual.scale';

interface Shown {
  layer: SceneLayer;
  scale: Vec2;
  layout: TextLayout;
  /** The text `layout` was made for; typing may be a step ahead of it. */
  text: string;
}

function shown(): Shown | null {
  const s = textSession();
  if (!s?.canvas()) return null;
  const clip = project.clips[s.clip];
  if (!isTextClip(clip)) return null;
  const layer = layerOf(clip);
  const l = layoutOf(clip);
  return layer && l ? { layer, scale: shownV(clip, SCALE), layout: l.layout, text: l.text } : null;
}

let field: HTMLTextAreaElement | undefined;

/** Puts the keyboard into the canvas editor. */
export function focusText(): void {
  field?.focus({ preventScroll: true });
}

/**
 * Writes the session's selection into the field. The session owns it: WebKitGTK
 * collapses the selection of a field by itself after focusing or moving it, so
 * the field only mirrors it, right before a key or an insertion takes effect.
 */
function pushSelection(): void {
  const st = textSession()?.state();
  if (!field || !st) return;
  const [a, b] = range(st);
  if (field.value !== st.text) field.value = st.text;
  if (field.selectionStart !== a || field.selectionEnd !== b)
    field.setSelectionRange(a, b, st.head < st.anchor ? 'backward' : 'forward');
}

/** Whether a canvas point is on the text being edited. */
export function overEditedText(ctx: StageCtx, p: Vec2): boolean {
  const s = shown();
  if (!s) return false;
  const q = toLocal(s.layer, p);
  const m = 10 / Math.max(1e-6, zoomOf(ctx.view()));
  return Math.abs(q.x) <= s.layer.w / 2 + m && Math.abs(q.y) <= s.layer.h / 2 + m;
}

const posAt = (s: Shown, p: Vec2): CaretPos => {
  const q = toText(s.layer, s.scale, p, (x, y) => unwarpPoint(s.layout.warp, x, y));
  return hitText(s.layout, q.x, q.y);
};

/** Offset under a canvas point in any text layer (to open the editor there). */
export function offsetAt(layer: SceneLayer, p: Vec2): number | undefined {
  const l = layoutOf(layer.clip);
  if (!l) return undefined;
  return posAt({ layer, scale: shownV(layer.clip, SCALE), ...l }, p).offset;
}

/** Click, drag, Shift+click, double and triple click inside the edited text. */
export function startSelect(e: PointerEvent, ctx: StageCtx, clicks: number): void {
  const session = textSession();
  const s = shown();
  if (!session || !s) return;
  e.preventDefault();
  focusText();
  const { text, anchor } = session.state();
  const hit = posAt(s, toCanvas(ctx, e));
  const unit = (o: number): [number, number] =>
    clicks === 2 ? wordAt(text, o) : clicks >= 3 ? lineAt(text, o) : [o, o];
  const first = e.shiftKey && clicks === 1 ? ([anchor, anchor] as [number, number]) : unit(hit.offset);
  const extend = (p: CaretPos): void => {
    const [a, b] = unit(p.offset);
    if (p.offset < first[0]) session.select(first[1], a);
    else session.select(first[0], Math.max(b, first[1]), p.up);
    pushSelection();
  };
  extend(hit);
  dragPointer(ctx.host(), e, {
    move: (ev) => {
      const now = shown();
      if (now && textSession() === session) extend(posAt(now, toCanvas(ctx, ev)));
    },
    up: () => undefined,
    cancel: () => undefined,
  });
}

export function TextEditor(props: { ctx: StageCtx }): JSX.Element {
  const [focused, setFocused] = createSignal(false);
  /** Restarts the blink: the caret is solid while typing. */
  const [beat, setBeat] = createSignal(0);
  /** Column that Up and Down keep. */
  let column: number | null = null;
  let before = 0;

  const view = createMemo(shown);
  const active = (): boolean => !!textSession()?.canvas();

  // Every way out other than the keyboard.
  createEffect(
    on([() => ui.selection.length === 1 && ui.selection[0], playing, () => ui.sourcePreviewId], ([id, on, src]) => {
      const s = textSession();
      if (s && (id !== s.clip || on || (src && s.canvas()))) closeText();
    }),
  );
  createEffect(() => {
    const s = textSession();
    if (s && !project.clips[s.clip]) closeText();
  });
  onCleanup(closeText);

  // Opening: the field takes the focus with the initial selection.
  createEffect(
    on(active, (now, was) => {
      if (!now || was) return;
      column = null;
      queueMicrotask(() => {
        focusText();
        pushSelection();
      });
    }),
  );
  // Undo, find & replace or the inspector changed the text.
  createEffect(() => {
    const st = textSession()?.state();
    if (!st || !field || textSession()?.composing()) return;
    if (field.value !== st.text) pushSelection();
  });

  /** The caret in straight text coordinates; estimated while the layout is a step behind. */
  const caret = createMemo((): { rect: SelRect; pos: CaretPos } | null => {
    const v = view();
    const s = textSession();
    if (!v || !s) return null;
    const pos = s.caret();
    const { text } = s.state();
    let at = pos;
    let ahead = 0;
    if (text !== v.text) {
      const ch = changeOf(v.text, text, pos.offset);
      at = { offset: Math.min(ch.at + ch.removed, v.text.length) };
      const c = project.clips[s.clip];
      const px = isTextClip(c) ? styleOf(c).fontSize * (canvasShort() / 1080) : 20;
      const added = text.slice(ch.at, ch.at + ch.inserted);
      if (!added.includes('\n')) ahead = added.length * px * 0.5;
    }
    const c = caretAt(v.layout, at);
    const rtl = v.layout.lines[c.line]?.rtl;
    const h = c.h * 0.86;
    return { rect: { x: c.x + (rtl ? -ahead : ahead), y: c.y + (c.h - h) / 2, w: 0, h }, pos };
  });

  const path = (pts: Vec2[], close: boolean): string => {
    const v = view();
    if (!v) return '';
    return (
      pts
        .map((p, i) => {
          const q = toStage(props.ctx.view(), fromText(v.layer, v.scale, p));
          return `${i ? 'L' : 'M'}${q.x.toFixed(1)} ${q.y.toFixed(1)}`;
        })
        .join('') + (close ? 'Z' : '')
    );
  };
  const rects = createMemo((): string[] => {
    const v = view();
    const st = textSession()?.state();
    if (!v || !st || !hasRange(st)) return [];
    const [a, b] = range(st);
    return selectionRects(v.layout, a, b).map((r) => path(warpRect(v.layout.warp, r), true));
  });
  /** Text an input method is still composing is underlined. */
  const composed = createMemo((): string[] => {
    const v = view();
    const s = textSession();
    if (!v || !s?.composing()) return [];
    const end = s.state().head;
    return selectionRects(v.layout, Math.min(before, end), end).map((r) =>
      path(warpRect(v.layout.warp, { ...r, y: r.y + r.h * 0.9, h: r.h * 0.04 }), true),
    );
  });
  const caretPath = createMemo((): string => {
    const v = view();
    const c = caret();
    if (!v || !c) return '';
    const { x, y, h } = c.rect;
    return path([warpPoint(v.layout.warp, x, y), warpPoint(v.layout.warp, x, y + h)], false);
  });
  const fieldStyle = createMemo((): JSX.CSSProperties => {
    const v = view();
    const c = caret();
    const w = props.ctx.view();
    if (!v || !c) return { left: '0px', top: '0px' };
    const p = toStage(w, fromText(v.layer, v.scale, warpPoint(v.layout.warp, c.rect.x, c.rect.y)));
    const h = Math.max(12, Math.min(80, c.rect.h * Math.abs(v.scale.y) * zoomOf(w)));
    // Inside the stage: a field outside it would scroll the page to itself.
    return {
      left: `${Math.max(0, Math.min(w.w - 4, p.x))}px`,
      top: `${Math.max(0, Math.min(w.h - h - 2, p.y))}px`,
      height: `${h}px`,
      'font-size': `${Math.max(12, h * 0.8)}px`,
    };
  });
  createEffect(
    on(
      () => caret()?.pos.offset,
      () => setBeat((n) => n + 1),
    ),
  );

  const go = (e: KeyboardEvent, to: CaretPos): void => {
    e.preventDefault();
    const s = textSession();
    if (!s) return;
    s.select(e.shiftKey ? s.state().anchor : to.offset, to.offset, to.up);
    pushSelection();
  };
  const onKey = (e: KeyboardEvent): void => {
    const s = textSession();
    if (!s) return;
    if (!s.composing()) pushSelection();
    // The input method owns every key while it composes; WebKit reports the key
    // that ends the composition after it ended, with code 229.
    // eslint-disable-next-line @typescript-eslint/no-deprecated
    if (e.isComposing || e.keyCode === 229) return e.stopPropagation();
    const mod = e.ctrlKey || e.metaKey;
    const clip = project.clips[s.clip];
    const l = view()?.layout;
    const keep = column;
    column = null;
    if (e.key === 'Escape' || (e.key === 'Enter' && mod)) {
      e.preventDefault();
      e.stopPropagation();
      closeText();
      props.ctx.host().closest<HTMLElement>('.player')?.focus({ preventScroll: true });
      return;
    }
    if (mod && !e.altKey) {
      const k = e.code;
      const letter = k === 'KeyB' ? 'bold' : k === 'KeyI' ? 'italic' : k === 'KeyU' ? 'underline' : null;
      if (letter && !e.shiftKey && isTextClip(clip)) {
        e.preventDefault();
        e.stopPropagation();
        s.flush();
        toggleLetters(clip, letter);
        return;
      }
      if (k === 'KeyZ' || k === 'KeyY') {
        e.preventDefault();
        e.stopPropagation();
        void (k === 'KeyY' || e.shiftKey ? redo() : undo());
        return;
      }
      if (e.key === 'Home') return (e.stopPropagation(), go(e, { offset: 0 }));
      if (e.key === 'End') return (e.stopPropagation(), go(e, { offset: s.state().text.length }));
    }
    // Everything else belongs to the text; app shortcuts wait until it is closed.
    if (!(mod && ['KeyS', 'KeyE', 'KeyQ'].includes(e.code))) e.stopPropagation();
    if (!l || e.altKey) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      const st = s.state();
      const forward = (e.key === 'ArrowRight') !== !!l.lines[lineOf(l, s.caret())]?.rtl;
      const [a, b] = range(st);
      if (hasRange(st) && !e.shiftKey && !mod) go(e, { offset: forward ? b : a });
      else go(e, { offset: stepFrom(st.text, st.head, forward ? 1 : -1, mod) });
      return;
    }
    if (mod) return;
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      column = keep ?? caretAt(l, s.caret()).x;
      go(e, moveLine(l, s.caret(), e.key === 'ArrowUp' ? -1 : 1, column));
    } else if (e.key === 'Home') go(e, lineStart(l, s.caret()));
    else if (e.key === 'End') go(e, lineEnd(l, s.caret()));
    else if (e.key === 'Tab') e.preventDefault();
  };
  const onInput = (): void => {
    if (!field) return;
    column = null;
    const back = field.selectionDirection === 'backward';
    const [a, b] = [field.selectionStart, field.selectionEnd];
    textSession()?.type(field.value, back ? b : a, back ? a : b);
    setBeat((n) => n + 1);
  };

  return (
    <Show when={active()}>
      <svg class="overlay text-overlay" width={props.ctx.view().w} height={props.ctx.view().h}>
        <For each={rects()}>{(d) => <path class="text-selection" d={d} />}</For>
        <For each={composed()}>{(d) => <path class="text-composing" d={d} />}</For>
        <Show when={beat() >= 0 && caretPath()} keyed>
          {(d) => (
            <>
              <path class={`text-caret-edge ${focused() ? 'blink' : ''}`} d={d} />
              <path class={`text-caret ${focused() ? 'blink' : ''}`} d={d} />
            </>
          )}
        </Show>
      </svg>
      <textarea
        ref={(el) => {
          field = el;
          onCleanup(() => {
            if (field === el) field = undefined;
          });
        }}
        class="text-input"
        aria-label={t('Edit text on canvas')}
        wrap="off"
        rows={1}
        spellcheck={false}
        autocapitalize="off"
        autocomplete="off"
        dir="auto"
        style={fieldStyle()}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onKeyDown={onKey}
        onBeforeInput={() => {
          if (!textSession()?.composing()) pushSelection();
        }}
        onInput={onInput}
        onPaste={() => {
          textSession()?.flush();
          pushSelection();
        }}
        onCompositionStart={() => {
          before = textSession()?.state().head ?? 0;
          textSession()?.setComposing(true);
        }}
        onCompositionEnd={() => {
          textSession()?.setComposing(false);
          onInput();
        }}
      />
    </Show>
  );
}

/** Test and debug view of the editor. */
export function describeText(): unknown {
  const s = textSession();
  if (!s) return null;
  const st = s.state();
  const clip = project.clips[s.clip];
  return {
    ...st,
    canvas: s.canvas(),
    composing: s.composing(),
    scalarHead: toScalar(st.text, st.head),
    shown: clip ? contentOf(clip) : null,
    spans: clip ? spansOf(clip) : [],
  };
}
