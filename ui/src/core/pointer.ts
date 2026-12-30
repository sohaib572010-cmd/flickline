// One pointer drag, with every way it can end.
export interface DragHandlers {
  move: (e: PointerEvent) => void;
  /** Released, or the pointer was taken away after the last move. */
  up: (e: PointerEvent) => void;
  /** The system took the pointer (`pointercancel`). */
  cancel: (e: PointerEvent) => void;
}

/** Follows the pointer that `down` pressed until it is released. */
export function dragPointer(el: Element, down: PointerEvent, h: DragHandlers): void {
  const id = down.pointerId;
  try {
    el.setPointerCapture(id);
  } catch {
    /* the pointer is already gone */
  }
  let done = false;
  const mine = (e: PointerEvent): boolean => e.pointerId === id;
  const move = (e: Event): void => {
    if (mine(e as PointerEvent)) h.move(e as PointerEvent);
  };
  const end = (e: Event): void => {
    const ev = e as PointerEvent;
    if (done || !mine(ev)) return;
    done = true;
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointercancel', end);
    el.removeEventListener('lostpointercapture', end);
    window.removeEventListener('pointerup', end);
    if (ev.type === 'pointercancel') h.cancel(ev);
    else h.up(ev);
  };
  el.addEventListener('pointermove', move);
  el.addEventListener('pointercancel', end);
  el.addEventListener('lostpointercapture', end);
  window.addEventListener('pointerup', end);
}
