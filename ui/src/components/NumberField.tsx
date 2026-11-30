import { createSignal, type JSX } from 'solid-js';
import { clamp } from '../core/util';

export interface NumberFieldProps {
  value: number;
  min?: number | undefined;
  max?: number | undefined;
  step?: number | undefined;
  decimals?: number | undefined;
  unit?: string | undefined;
  label?: string | undefined;
  width?: number | undefined;
  onInput: (v: number) => void;
  onStart?: (() => void) | undefined;
  onEnd?: (() => void) | undefined;
}

/** Numeric input with scrub-drag on its label/unit and arrow-key stepping. */
export function NumberField(props: NumberFieldProps): JSX.Element {
  const [editing, setEditing] = createSignal<string | null>(null);
  const fmt = (v: number): string =>
    props.decimals !== undefined ? v.toFixed(props.decimals) : String(Math.round(v * 100) / 100);
  const lim = (v: number): number => clamp(v, props.min ?? -Infinity, props.max ?? Infinity);
  const commit = (): void => {
    const s = editing();
    setEditing(null);
    if (s === null) return;
    const v = Number(s);
    if (Number.isFinite(v)) {
      props.onStart?.();
      props.onInput(lim(v));
      props.onEnd?.();
    }
  };
  const scrub = (e: PointerEvent): void => {
    e.preventDefault();
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const x0 = e.clientX;
    const v0 = props.value;
    const step = props.step ?? 1;
    props.onStart?.();
    const move = (ev: PointerEvent): void =>
      props.onInput(lim(v0 + Math.round((ev.clientX - x0) / 2) * step * (ev.shiftKey ? 10 : 1)));
    const up = (): void => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('lostpointercapture', up);
      props.onEnd?.();
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('lostpointercapture', up);
  };
  return (
    <span class="numfield" style={props.width ? { width: `${props.width}px` } : undefined}>
      {props.label && (
        <span class="label" onPointerDown={scrub}>
          {props.label}
        </span>
      )}
      <input
        value={editing() ?? fmt(props.value)}
        onFocus={(e) => {
          setEditing(fmt(props.value));
          e.currentTarget.select();
        }}
        onInput={(e) => setEditing(e.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === 'Enter') e.currentTarget.blur();
          else if (e.key === 'Escape') {
            setEditing(null);
            e.currentTarget.blur();
          } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
            e.preventDefault();
            const d = (props.step ?? 1) * (e.shiftKey ? 10 : 1) * (e.key === 'ArrowUp' ? 1 : -1);
            props.onStart?.();
            props.onInput(lim(props.value + d));
            props.onEnd?.();
            setEditing(fmt(lim(props.value + d)));
          }
        }}
      />
      {props.unit && (
        <span class="unit" onPointerDown={scrub}>
          {props.unit}
        </span>
      )}
    </span>
  );
}
