// Dragging items from the panels onto the picture or the timeline.
//
// Built on pointer events: HTML5 drag and drop in WebKitGTK swallows pointer
// events and often loses `dragleave` and `drop`. The zone under the pointer
// shows what dropping would do; nothing is changed before the release.
import type { TimeRange } from './ipc/model';
import { keyOf, noteUsed } from './library';
import { dragPointer } from './pointer';

export type DragKind =
  | 'media'
  | 'sfx'
  | 'sticker'
  | 'shape'
  | 'text'
  | 'template'
  | 'effect'
  | 'filter'
  | 'adjustment'
  | 'transition'
  | 'preset';

export interface DragPayload {
  kind: DragKind;
  id: string;
  /** All dragged items of the kind, `id` among them. */
  ids?: string[];
  /** A part of the file instead of the marked one. */
  part?: TimeRange;
  tracks?: 'both' | 'video' | 'audio';
}

/** Where the pointer is, and what is held. */
export type DragPoint = Pick<PointerEvent, 'clientX' | 'clientY' | 'ctrlKey' | 'shiftKey' | 'altKey'>;

export interface DropZone {
  el: HTMLElement;
  /** Returns true when the zone shows the item itself (no thumbnail needed). */
  over(p: DragPayload, e: DragPoint): boolean;
  /** The pointer left, or the drag was abandoned: show nothing any more. */
  leave(): void;
  drop(p: DragPayload, e: DragPoint): void;
}

const zones = new Set<DropZone>();

export function registerZone(z: DropZone): () => void {
  zones.add(z);
  return () => {
    zones.delete(z);
  };
}

function zoneAt(x: number, y: number): DropZone | null {
  for (const z of zones) {
    const r = z.el.getBoundingClientRect();
    if (r.width > 0 && x >= r.left && x < r.right && y >= r.top && y < r.bottom) return z;
  }
  return null;
}

/** Drops something that did not come from a panel (files). False: nothing takes it there. */
export function dropAt(p: DragPayload, e: DragPoint): boolean {
  const z = zoneAt(e.clientX, e.clientY);
  z?.drop(p, e);
  return z !== null;
}

/** Pixels the pointer has to travel before a press becomes a drag. */
const THRESHOLD = 4;

/** Follows a press on a panel item; `ghost` makes the picture that travels along. */
export function startDrag(p: DragPayload, ghost: () => HTMLElement, down: PointerEvent, onStart?: () => void): void {
  if (down.button !== 0) return;
  const el = down.currentTarget as HTMLElement;
  let pic: HTMLElement | null = null;
  let zone: DropZone | null = null;
  let last: DragPoint = down;
  let done = false;

  const begin = (): void => {
    pic = ghost();
    pic.classList.add('drag-ghost');
    document.body.append(pic);
    document.body.classList.add('dragging');
    window.addEventListener('keydown', key, true);
    window.addEventListener('keyup', key, true);
    window.addEventListener('blur', abandon);
    onStart?.();
  };
  const show = (e: DragPoint): void => {
    last = e;
    const next = zoneAt(e.clientX, e.clientY);
    if (next !== zone) {
      zone?.leave();
      zone = next;
    }
    const own = zone?.over(p, e) ?? false;
    if (!pic) return;
    pic.style.transform = `translate(${e.clientX + 10}px, ${e.clientY + 12}px)`;
    pic.style.opacity = own ? '0' : '1';
  };
  const finish = (): void => {
    done = true;
    pic?.remove();
    document.body.classList.remove('dragging');
    window.removeEventListener('keydown', key, true);
    window.removeEventListener('keyup', key, true);
    window.removeEventListener('blur', abandon);
  };
  const abandon = (): void => {
    if (done) return;
    finish();
    zone?.leave();
  };
  const key = (e: KeyboardEvent): void => {
    if (e.type === 'keydown' && e.key === 'Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      abandon();
    } else if (['Control', 'Shift', 'Alt'].includes(e.key)) {
      // A modifier changes what the drop does: show it without a move.
      e.preventDefault();
      show({
        clientX: last.clientX,
        clientY: last.clientY,
        ctrlKey: e.ctrlKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
      });
    }
  };

  dragPointer(el, down, {
    move: (e) => {
      if (done) return;
      if (!pic) {
        if (Math.hypot(e.clientX - down.clientX, e.clientY - down.clientY) < THRESHOLD) return;
        begin();
      }
      show(e);
    },
    up: (e) => {
      if (!pic) return;
      swallowClick();
      if (done) return;
      const z = zone;
      finish();
      if (z && p.kind !== 'media') noteUsed(keyOf(p.kind, p.id));
      z?.drop(p, e);
    },
    cancel: abandon,
  });
}

/** The release of a drag is not a click on the item it started from. */
function swallowClick(): void {
  const stop = (e: Event): void => {
    e.stopPropagation();
    e.preventDefault();
  };
  window.addEventListener('click', stop, { capture: true, once: true });
  setTimeout(() => window.removeEventListener('click', stop, true), 0);
}

/** A copy of the item's thumbnail to carry along. */
export function thumbGhost(item: HTMLElement, count = 1): HTMLElement {
  const src = item.querySelector<HTMLElement>('.thumb, .cov') ?? item;
  const r = src.getBoundingClientRect();
  const box = document.createElement('div');
  const copy = src.cloneNode(true) as HTMLElement;
  for (const b of copy.querySelectorAll('button')) b.remove();
  const k = Math.min(1, 120 / Math.max(1, r.width));
  Object.assign(copy.style, { width: `${r.width * k}px`, height: `${r.height * k}px`, margin: '0' });
  box.append(copy);
  if (count > 1) {
    const n = document.createElement('b');
    n.textContent = String(count);
    box.append(n);
  }
  return box;
}

/** `onPointerDown` of a panel item. */
export const dragItem =
  (payload: () => DragPayload, onStart?: () => void) =>
  (e: PointerEvent): void => {
    if ((e.target as Element).closest('button, input')) return;
    const item = e.currentTarget as HTMLElement;
    const p = payload();
    startDrag(p, () => thumbGhost(item, p.ids?.length), e, onStart);
  };
