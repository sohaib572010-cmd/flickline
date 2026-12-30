// Colour button with a popover: square, hue, opacity, hex, swatches, eyedropper.
import { For, Show, createSignal, onCleanup, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import type { Color } from '../core/ipc/model';
import {
  colorOf,
  colorsIn,
  cssOf,
  fromHsv,
  hexOf,
  parseHex,
  pickFromCanvas,
  recentColors,
  rememberColor,
  toHsv,
} from '../core/color';
import { project } from '../core/store/project';
import { dragPointer } from '../core/pointer';
import { clamp } from '../core/util';
import { Icon } from './Icon';
import { NumberField } from './NumberField';
import { t } from '../core/i18n';
import './color.css';

const BASIC = [
  '#ffffff',
  '#000000',
  '#8e8e93',
  '#ff453a',
  '#ff9f0a',
  '#ffd60a',
  '#32d74b',
  '#00c7be',
  '#0a84ff',
  '#bf5af2',
  '#ff375f',
];

export interface ColorPickerProps {
  value: Color;
  onInput: (c: Color) => void;
  onStart?: (() => void) | undefined;
  onEnd?: (() => void) | undefined;
  label: string;
  /** Offers opacity. */
  alpha?: boolean | undefined;
  mixed?: boolean | undefined;
}

export function ColorPicker(props: ColorPickerProps): JSX.Element {
  let button!: HTMLButtonElement;
  const [at, setAt] = createSignal<{ x: number; y: number } | null>(null);
  const [projectColors, setProjectColors] = createSignal<string[]>([]);
  const [text, setText] = createSignal<string | null>(null);
  // Grey has no hue and black no saturation: keep what was chosen.
  let hue = 0;
  let sat = 0;
  const hsv = (): { h: number; s: number; v: number } => {
    const c = toHsv(props.value);
    if (c.s > 0.001 && c.v > 0.001) hue = c.h;
    if (c.v > 0.001) sat = c.s;
    return { h: hue, s: sat, v: c.v };
  };
  const alpha = (): number => props.value.a;
  const one = (c: Color): void => {
    props.onStart?.();
    props.onInput(props.alpha ? c : { ...c, a: alpha() });
    props.onEnd?.();
    rememberColor(c);
  };
  /** Drags inside `el`; `f` gets the position in it, 0..1. */
  const drag = (e: PointerEvent, f: (x: number, y: number) => Color): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    let last = props.value;
    const apply = (ev: PointerEvent): void => {
      last = f(clamp((ev.clientX - r.left) / r.width, 0, 1), clamp((ev.clientY - r.top) / r.height, 0, 1));
      props.onInput(last);
    };
    props.onStart?.();
    apply(e);
    dragPointer(el, e, {
      move: apply,
      up: () => {
        props.onEnd?.();
        rememberColor(last);
      },
      cancel: () => props.onEnd?.(),
    });
  };
  const square = (e: PointerEvent): void => {
    const { h } = hsv();
    // eslint-disable-next-line solid/reactivity -- reads the state at the pointer
    drag(e, (x, y) => {
      sat = x;
      return fromHsv({ h, s: x, v: 1 - y }, alpha());
    });
  };
  const hueBar = (e: PointerEvent): void => {
    const { s, v } = hsv();
    // eslint-disable-next-line solid/reactivity -- reads the state at the pointer
    drag(e, (x) => {
      hue = x * 359.99;
      return fromHsv({ h: hue, s, v }, alpha());
    });
  };
  const alphaBar = (e: PointerEvent): void => {
    const c = { ...props.value };
    drag(e, (x) => ({ ...c, a: x }));
  };
  const toggle = (): void => {
    if (at()) return close();
    const r = button.getBoundingClientRect();
    setProjectColors(colorsIn(Object.values(project.clips)));
    const h = (props.alpha ? 366 : 341) + (projectColors().length ? 62 : 0);
    const y =
      r.bottom + h + 6 < window.innerHeight
        ? r.bottom + 4
        : Math.max(8, Math.min(r.top - h, window.innerHeight - h - 8));
    setAt({ x: clamp(r.right - 236, 8, window.innerWidth - 244), y });
    document.addEventListener('pointerdown', outside, true);
    window.addEventListener('keydown', onKey, true);
  };
  const close = (): void => {
    setAt(null);
    setText(null);
    document.removeEventListener('pointerdown', outside, true);
    window.removeEventListener('keydown', onKey, true);
  };
  let pop: HTMLDivElement | undefined;
  let picking = false;
  const outside = (e: Event): void => {
    const n = e.target as Node;
    if (!picking && !pop?.contains(n) && !button.contains(n)) close();
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key !== 'Escape') return;
    e.stopPropagation();
    e.preventDefault();
    close();
    button.focus();
  };
  onCleanup(close);
  const sample = async (): Promise<void> => {
    picking = true;
    const c = await pickFromCanvas();
    picking = false;
    if (c) one({ ...c, a: alpha() });
  };
  const commitText = (): void => {
    const c = parseHex(text() ?? '', alpha());
    if (text() !== null && c && hexOf(c) !== hexOf(props.value)) one(c);
    setText(null);
  };
  /** Arrow keys on the bars and the square. */
  const nudge = (e: KeyboardEvent, f: (dx: number, dy: number) => Color): void => {
    const s = e.shiftKey ? 0.1 : 0.01;
    const d = { ArrowLeft: [-s, 0], ArrowRight: [s, 0], ArrowUp: [0, -s], ArrowDown: [0, s] }[e.key];
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    props.onInput(f(d[0] ?? 0, d[1] ?? 0));
  };
  return (
    <>
      <button
        ref={button}
        type="button"
        class="color-btn"
        aria-label={props.label}
        aria-haspopup="dialog"
        aria-expanded={!!at()}
        onClick={toggle}
      >
        <span class="color-chip" style={{ '--c': cssOf(props.value) }} />
        <span class="mono muted">{props.mixed ? t('Mixed') : hexOf(props.value)}</span>
      </button>
      <Show when={at()}>
        {(p) => (
          <Portal>
            <div
              ref={(el) => (pop = el)}
              class="color-pop"
              role="dialog"
              aria-label={props.label}
              style={{ left: `${p().x}px`, top: `${p().y}px` }}
            >
              <div
                class="color-sv"
                role="slider"
                tabIndex={0}
                aria-label={t('Saturation and brightness')}
                aria-valuenow={Math.round(hsv().v * 100)}
                style={{ '--h': hsv().h }}
                onPointerDown={square}
                onKeyDown={(e) =>
                  nudge(e, (dx, dy) => {
                    const c = hsv();
                    sat = clamp(c.s + dx, 0, 1);
                    return fromHsv({ h: c.h, s: sat, v: clamp(c.v - dy, 0, 1) }, alpha());
                  })
                }
              >
                <span class="dot" style={{ left: `${hsv().s * 100}%`, top: `${(1 - hsv().v) * 100}%` }} />
              </div>
              <div
                class="color-bar hue"
                role="slider"
                tabIndex={0}
                aria-label={t('Hue')}
                aria-valuenow={Math.round(hsv().h)}
                onPointerDown={hueBar}
                onKeyDown={(e) =>
                  nudge(e, (dx) => {
                    const c = hsv();
                    hue = clamp(c.h + dx * 360, 0, 359.99);
                    return fromHsv({ ...c, h: hue }, alpha());
                  })
                }
              >
                <span class="dot" style={{ left: `${hsv().h / 3.6}%` }} />
              </div>
              <Show when={props.alpha}>
                <div
                  class="color-bar alpha"
                  role="slider"
                  tabIndex={0}
                  aria-label={t('Opacity')}
                  aria-valuenow={Math.round(alpha() * 100)}
                  style={{ '--c': cssOf({ ...props.value, a: 1 }) }}
                  onPointerDown={alphaBar}
                  onKeyDown={(e) => nudge(e, (dx) => ({ ...props.value, a: clamp(alpha() + dx, 0, 1) }))}
                >
                  <span class="dot" style={{ left: `${alpha() * 100}%` }} />
                </div>
              </Show>
              <div class="color-row">
                <input
                  class="field mono"
                  aria-label={t('Hex colour')}
                  spellcheck={false}
                  value={text() ?? hexOf(props.value)}
                  onFocus={(e) => e.currentTarget.select()}
                  onInput={(e) => setText(e.currentTarget.value)}
                  onBlur={commitText}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') commitText();
                    if (e.key !== 'Escape') e.stopPropagation();
                  }}
                />
                <Show when={props.alpha}>
                  <span class="mono muted">{Math.round(alpha() * 100)}%</span>
                </Show>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={t('Pick a colour from the preview')}
                  title={t('Pick a colour from the preview')}
                  onClick={() => void sample()}
                >
                  <Icon name="Pipette" size={14} />
                </button>
              </div>
              <div class="color-row rgb">
                <For each={['r', 'g', 'b'] as const}>
                  {(ch) => (
                    <NumberField
                      label={ch.toUpperCase()}
                      aria-label={{ r: t('Red'), g: t('Green'), b: t('Blue') }[ch]}
                      value={Math.round(props.value[ch] * 255)}
                      min={0}
                      max={255}
                      width={66}
                      onInput={(v) => props.onInput({ ...props.value, [ch]: v / 255 })}
                      onStart={props.onStart}
                      onEnd={props.onEnd}
                    />
                  )}
                </For>
              </div>
              <Show when={projectColors().length}>
                <div class="muted color-cap">{t('In this project')}</div>
                <div class="color-swatches">
                  <For each={projectColors()}>
                    {(hex) => (
                      <button
                        type="button"
                        class="color-chip"
                        style={{ '--c': hex }}
                        title={hex}
                        aria-label={hex}
                        onClick={() => one(colorOf(hex, alpha()))}
                      />
                    )}
                  </For>
                </div>
                <div class="muted color-cap">{t('Basic and recent')}</div>
              </Show>
              <div class="color-swatches">
                <For each={[...new Set([...BASIC, ...recentColors()])]}>
                  {(hex) => (
                    <button
                      type="button"
                      class="color-chip"
                      style={{ '--c': hex }}
                      title={hex}
                      aria-label={hex}
                      onClick={() => one(colorOf(hex, alpha()))}
                    />
                  )}
                </For>
              </div>
            </div>
          </Portal>
        )}
      </Show>
    </>
  );
}
