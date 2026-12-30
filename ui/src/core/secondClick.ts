// Projects open with one click. The second click of a habitual double click
// would then hit whatever the editor shows at that place, e.g. Import.

const WITHIN = 500;
const NEAR = 8;
const PRESS = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'dblclick'] as const;

let last = { x: 0, y: 0, t: -Infinity };
if (typeof window !== 'undefined')
  window.addEventListener('pointerdown', (e) => (last = { x: e.clientX, y: e.clientY, t: performance.now() }), true);

/** Ignores another press at the place of the one that led here, for the time of a double click. */
export function ignoreSecondClick(): void {
  const first = last;
  const left = first.t + WITHIN - performance.now();
  if (left <= 0) return;
  let pressed = false;
  const stop = () => PRESS.forEach((n) => window.removeEventListener(n, swallow, true));
  const swallow = (e: MouseEvent) => {
    if (e.type === 'pointerdown') {
      const near = Math.hypot(e.clientX - first.x, e.clientY - first.y) <= NEAR;
      if (!near || performance.now() - first.t > WITHIN) return stop();
      pressed = true;
    }
    if (!pressed) return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  PRESS.forEach((n) => window.addEventListener(n, swallow, true));
  // Long enough for the release of a press at the last moment.
  setTimeout(stop, left + WITHIN);
}
