import { onMount, type JSX } from 'solid-js';
import { dragPointer } from '../core/pointer';
import { clamp } from '../core/util';

export interface SliderProps {
  value: number;
  min: number;
  max: number;
  step?: number | undefined;
  /** Map value<->position logarithmically (speed). */
  log?: boolean | undefined;
  onInput: (v: number) => void;
  onStart?: (() => void) | undefined;
  onEnd?: (() => void) | undefined;
  /** Double-click. */
  onReset?: (() => void) | undefined;
  'aria-label'?: string | undefined;
}

const toPos = (p: SliderProps, v: number): number => {
  if (p.log) return (Math.log(v) - Math.log(p.min)) / (Math.log(p.max) - Math.log(p.min));
  return (v - p.min) / (p.max - p.min || 1);
};
const fromPos = (p: SliderProps, x: number): number => {
  let v = p.log ? Math.exp(Math.log(p.min) + x * (Math.log(p.max) - Math.log(p.min))) : p.min + x * (p.max - p.min);
  if (p.step) v = Math.round(v / p.step) * p.step;
  return clamp(v, p.min, p.max);
};

export function Slider(props: SliderProps): JSX.Element {
  let el!: HTMLDivElement;
  const valueAt = (clientX: number, rect: DOMRect): number =>
    fromPos(props, clamp((clientX - rect.left) / Math.max(1, rect.width), 0, 1));
  const onDown = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    el.focus({ preventScroll: true });
    // Measured once: pointermove never forces a layout.
    const rect = el.getBoundingClientRect();
    // Shift: ten times finer, from where it was pressed.
    let [fineX, fineV]: [number, number] = [NaN, 0];
    const apply = (ev: PointerEvent): void => {
      if (!ev.shiftKey) {
        fineX = NaN;
        props.onInput(valueAt(ev.clientX, rect));
        return;
      }
      if (Number.isNaN(fineX)) [fineX, fineV] = [ev.clientX, toPos(props, props.value)];
      props.onInput(fromPos(props, clamp(fineV + (ev.clientX - fineX) / Math.max(1, rect.width) / 10, 0, 1)));
    };
    const end = (): void => props.onEnd?.();
    props.onStart?.();
    apply(e);
    dragPointer(el, e, { move: apply, up: end, cancel: end });
  };
  const onKey = (e: KeyboardEvent): void => {
    const step = props.step ?? (props.max - props.min) / 100;
    const by =
      e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : 0;
    let v: number;
    if (by) v = clamp(props.value + by * step * (e.shiftKey ? 10 : 1), props.min, props.max);
    else if (e.key === 'Home') v = props.min;
    else if (e.key === 'End') v = props.max;
    else return;
    e.preventDefault();
    e.stopPropagation();
    if (v === props.value) return;
    keyed = true;
    props.onInput(v);
  };
  // Key presses are one edit until the slider loses the focus or rests.
  let keyed = false;
  const onBlur = (): void => {
    if (keyed) props.onEnd?.();
    keyed = false;
  };
  // The wheel belongs to the panel's scrolling unless this slider has the focus.
  const onWheel = (e: WheelEvent): void => {
    if (document.activeElement !== el || !e.deltaY) return;
    e.preventDefault();
    const step = props.step ?? (props.max - props.min) / 100;
    const v = clamp(props.value - Math.sign(e.deltaY) * step * (e.shiftKey ? 10 : 1), props.min, props.max);
    if (v === props.value) return;
    keyed = true;
    props.onInput(v);
  };
  onMount(() => el.addEventListener('wheel', onWheel, { passive: false }));
  const pct = (): string => `${clamp(toPos(props, props.value), 0, 1) * 100}%`;
  return (
    <div
      ref={el}
      class="slider"
      role="slider"
      tabIndex={0}
      aria-valuemin={props.min}
      aria-valuemax={props.max}
      aria-valuenow={props.value}
      aria-label={props['aria-label']}
      onPointerDown={onDown}
      onDblClick={() => props.onReset?.()}
      onKeyDown={onKey}
      onBlur={onBlur}
    >
      <div class="track" />
      <div class="fill" style={{ width: pct() }} />
      <div class="thumb" style={{ left: pct() }} />
    </div>
  );
}
