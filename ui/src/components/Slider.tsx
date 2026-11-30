import { createSignal, type JSX } from 'solid-js';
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
  // While dragging, the thumb follows the pointer directly instead of waiting
  // for the edit to round-trip through the backend and the project store.
  const [drag, setDrag] = createSignal<number | null>(null);
  const shown = (): number => drag() ?? props.value;
  const valueAt = (clientX: number, rect: DOMRect): number =>
    fromPos(props, clamp((clientX - rect.left) / Math.max(1, rect.width), 0, 1));
  const onDown = (e: PointerEvent): void => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    // Cache bounding rect at drag start so pointermove never forces layout reflow.
    let rect = el.getBoundingClientRect();
    let ended = false;
    const apply = (ev: PointerEvent): void => {
      if (rect.width <= 0) rect = el.getBoundingClientRect();
      const v = valueAt(ev.clientX, rect);
      setDrag(v);
      props.onInput(v);
    };
    props.onStart?.();
    apply(e);
    const move = (ev: PointerEvent): void => apply(ev);
    const up = (): void => {
      if (ended) return;
      ended = true;
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      el.removeEventListener('lostpointercapture', up);
      setDrag(null);
      props.onEnd?.();
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    el.addEventListener('lostpointercapture', up);
  };
  const onKey = (e: KeyboardEvent): void => {
    const step = props.step ?? (props.max - props.min) / 100;
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') props.onInput(clamp(props.value + step, props.min, props.max));
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown')
      props.onInput(clamp(props.value - step, props.min, props.max));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const pct = (): string => `${clamp(toPos(props, shown()), 0, 1) * 100}%`;
  return (
    <div
      ref={el}
      class="slider"
      role="slider"
      tabIndex={0}
      aria-valuemin={props.min}
      aria-valuemax={props.max}
      aria-valuenow={shown()}
      aria-label={props['aria-label']}
      onPointerDown={onDown}
      onKeyDown={onKey}
    >
      <div class="track" />
      <div class="fill" style={{ width: pct() }} />
      <div class="thumb" style={{ left: pct() }} />
    </div>
  );
}
