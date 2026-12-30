import { useRowLabel } from './rowLabel';
import { createSignal, type JSX } from 'solid-js';
import { clamp } from '../core/util';
import { calculate } from '../core/calc';
import { t } from '../core/i18n';
import { scrub } from './scrub';

export interface NumberFieldProps {
  value: number;
  min?: number | undefined;
  max?: number | undefined;
  step?: number | undefined;
  decimals?: number | undefined;
  unit?: string | undefined;
  label?: string | undefined;
  'aria-label'?: string | undefined;
  width?: number | undefined;
  /** Several clips with different values are selected. */
  mixed?: boolean | undefined;
  /** `delta`: how far a drag went, so that several clips can keep their distance. */
  onInput: (v: number, delta?: number) => void;
  onStart?: (() => void) | undefined;
  onEnd?: (() => void) | undefined;
}

/** Numeric input with scrub-drag on its label/unit and arrow-key stepping. */
export function NumberField(props: NumberFieldProps): JSX.Element {
  const row = useRowLabel();
  const [editing, setEditing] = createSignal<string | null>(null);
  const fmt = (v: number): string =>
    props.decimals !== undefined ? v.toFixed(props.decimals) : String(Math.round(v * 100) / 100);
  const lim = (v: number): number => clamp(v, props.min ?? -Infinity, props.max ?? Infinity);
  const shown = (): string => (props.mixed ? '' : fmt(props.value));
  // Arrow keys are one edit until the field loses the focus or rests.
  let keyed = false;
  const commit = (): void => {
    const s = editing();
    setEditing(null);
    const v = s === null ? NaN : calculate(s);
    // Leaving the field without a change is not an edit.
    if (
      s !== null &&
      s.trim() !== '' &&
      Number.isFinite(v) &&
      s !== shown() &&
      (props.mixed || lim(v) !== props.value)
    ) {
      props.onStart?.();
      props.onInput(lim(v));
      props.onEnd?.();
    } else if (keyed) props.onEnd?.();
    keyed = false;
  };
  const onScrub = (e: PointerEvent): void => scrub(props, e);
  return (
    <span class="numfield" style={props.width ? { width: `${props.width}px` } : undefined}>
      {props.label && (
        <span class="label" onPointerDown={onScrub}>
          {props.label}
        </span>
      )}
      <input
        aria-label={props['aria-label'] ?? props.label ?? row()}
        inputmode="decimal"
        value={editing() ?? shown()}
        placeholder={props.mixed ? t('Mixed') : undefined}
        onFocus={(e) => {
          setEditing(shown());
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
            const d = (props.step ?? 1) * (e.shiftKey ? 10 : e.altKey ? 0.1 : 1) * (e.key === 'ArrowUp' ? 1 : -1);
            const typed = editing()?.trim() ? calculate(editing() ?? '') : NaN;
            const v = lim((Number.isFinite(typed) ? typed : props.value) + d);
            keyed = true;
            props.onInput(v);
            setEditing(fmt(v));
          }
        }}
      />
      {props.unit && (
        <span class="unit" onPointerDown={onScrub}>
          {props.unit}
        </span>
      )}
    </span>
  );
}
