// Runs one gesture: pointer, keys, scrolling at the edges and every way to end.
import type { LiveReply } from '../../../core/ipc/model';
import { beginLive, type LiveEdit } from '../../../core/live';
import { dragPointer } from '../../../core/pointer';
import { ui } from '../../../core/store/ui';
import { HEADER_W, RULER_H, SCROLLBAR } from '../geometry';
import type { Fx, Gesture, Point, Tl } from '../view';

const EDGE_X = 48;
const EDGE_Y = 24;
const MAX_SPEED = 1200;
/** Pixels before a press becomes a drag. */
const THRESHOLD = 4;

export const pointOf = (tl: Tl, e: MouseEvent): Point => {
  const r = tl.el.getBoundingClientRect();
  return {
    x: e.clientX - r.left,
    y: e.clientY - r.top,
    ctrl: e.ctrlKey || e.metaKey,
    shift: e.shiftKey,
    alt: e.altKey,
  };
};

let running: (() => void) | null = null;
export const gestureRunning = (): boolean => running !== null;
/** Abandons the running gesture (the timeline goes away). */
export const abortGesture = (): void => running?.();

export function runGesture(tl: Tl, down: PointerEvent, g: Gesture): void {
  running?.();
  const p0 = pointOf(tl, down);
  let last = p0;
  let done = false;
  let raf = 0;
  let before = 0;
  // An edge scrolls once the pointer has gone towards it, not because the
  // press happened to be near it.
  const near = { left: true, right: true, top: true, bottom: true };

  const speed = (): { x: number; y: number } => {
    const { w, h } = tl.size();
    const mode = g.scroll ?? 'x';
    if (mode === 'none') return { x: 0, y: 0 };
    const d = { left: last.x - HEADER_W, right: w - last.x, top: last.y - RULER_H, bottom: h - SCROLLBAR - last.y };
    const d0 = { left: p0.x - HEADER_W, right: w - p0.x, top: p0.y - RULER_H, bottom: h - SCROLLBAR - p0.y };
    const pull = (side: keyof typeof d, zone: number): number => {
      if (d[side] > zone) near[side] = false;
      if (d[side] > zone || (near[side] && d0[side] - d[side] < 12)) return 0;
      return Math.min(1, (zone - d[side]) / zone) ** 2 * MAX_SPEED;
    };
    return {
      x: pull('right', EDGE_X) - pull('left', EDGE_X),
      y: mode === 'xy' ? (pull('bottom', EDGE_Y) - pull('top', EDGE_Y)) / 2 : 0,
    };
  };
  const tick = (now: number): void => {
    raf = 0;
    if (done) return;
    const v = speed();
    if (!v.x && !v.y) {
      before = 0;
      return;
    }
    const dt = before ? Math.min(0.05, (now - before) / 1000) : 1 / 60;
    before = now;
    const [x, y] = [ui.scrollX, ui.scrollY];
    tl.setScroll(x + v.x * dt, y + v.y * dt);
    if (ui.scrollX !== x || ui.scrollY !== y) g.move(last);
    raf = requestAnimationFrame(tick);
  };
  const step = (p: Point): void => {
    last = p;
    g.move(p);
    if (!raf && !done) raf = requestAnimationFrame(tick);
  };
  const key = (e: KeyboardEvent): void => {
    if (e.type === 'keydown' && e.key === 'Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      abort();
    } else if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) {
      if (e.key === 'Alt') e.preventDefault();
      step({ ...last, ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey, alt: e.altKey });
    } else if (e.type === 'keydown' && g.key?.(e)) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  };
  const finish = (): void => {
    done = true;
    running = null;
    cancelAnimationFrame(raf);
    tl.el.style.cursor = '';
    window.removeEventListener('keydown', key, true);
    window.removeEventListener('keyup', key, true);
    window.removeEventListener('blur', abort);
  };
  const abort = (): void => {
    if (done) return;
    finish();
    g.cancel();
  };
  running = abort;
  if (g.cursor) tl.el.style.cursor = g.cursor;
  window.addEventListener('keydown', key, true);
  window.addEventListener('keyup', key, true);
  window.addEventListener('blur', abort);
  dragPointer(tl.el, down, {
    move: (e) => {
      if (!done) step(pointOf(tl, e));
    },
    up: (e) => {
      if (done) return;
      finish();
      g.end(e.type === 'pointerup' ? pointOf(tl, e) : last);
    },
    cancel: abort,
  });
}

/** A press that is a click, or becomes `drag` once the pointer moves. */
export function press(
  p0: Point,
  o: { click?: (p: Point) => void; drag: () => Gesture | null; cursor?: string },
): Gesture {
  let inner: Gesture | null = null;
  let tried = false;
  return {
    ...(o.cursor ? { cursor: o.cursor } : {}),
    get scroll() {
      return inner ? (inner.scroll ?? 'x') : 'none';
    },
    move(p) {
      if (!tried) {
        if (Math.hypot(p.x - p0.x, p.y - p0.y) < THRESHOLD) return;
        tried = true;
        inner = o.drag();
      }
      inner?.move(p);
    },
    key: (e) => inner?.key?.(e) ?? false,
    end(p) {
      if (inner) inner.end(p);
      else if (!tried) o.click?.(p);
    },
    cancel: () => inner?.cancel(),
  };
}

/** The live edit of a gesture; ending it from elsewhere (Esc, another command) ends the gesture. */
export const beginEdit = (label: string, onReply?: (r: LiveReply) => void): LiveEdit =>
  beginLive(label, { onEnd: () => abortGesture(), ...(onReply ? { onReply } : {}) });

/** Shows `fx` for the gesture; the returned function takes it away again unless another one took over. */
export function useFx(tl: Tl): { set: (fx: Fx) => void; clear: () => void } {
  let mine: Fx | null = null;
  return {
    set(fx) {
      tl.fx = mine = fx;
      tl.paint();
    },
    clear() {
      if (tl.fx === mine) tl.fx = {};
      tl.paint();
    },
  };
}
