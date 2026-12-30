// Dragging a label or unit sideways changes the number next to it.
import { dragPointer } from '../core/pointer';
import { clamp } from '../core/util';

export interface ScrubTarget {
  value: number;
  min?: number | undefined;
  max?: number | undefined;
  step?: number | undefined;
  onInput: (v: number, delta?: number) => void;
  onStart?: (() => void) | undefined;
  onEnd?: (() => void) | undefined;
}

/** Follows the pointer; Shift is ten times coarser, Alt ten times finer. A click changes nothing. */
export function scrub(p: ScrubTarget, e: PointerEvent): void {
  if (e.button !== 0) return;
  e.preventDefault();
  const x0 = e.clientX;
  const v0 = p.value;
  let started = false;
  const end = (): void => {
    if (started) p.onEnd?.();
  };
  dragPointer(e.currentTarget as HTMLElement, e, {
    move: (ev) => {
      const dx = ev.clientX - x0;
      if (!started) {
        if (Math.abs(dx) < 2) return;
        started = true;
        p.onStart?.();
      }
      const by = Math.round(dx / 2) * (p.step ?? 1) * (ev.shiftKey ? 10 : ev.altKey ? 0.1 : 1);
      const v = clamp(v0 + by, p.min ?? -Infinity, p.max ?? Infinity);
      p.onInput(v, v - v0);
    },
    up: end,
    cancel: end,
  });
}
