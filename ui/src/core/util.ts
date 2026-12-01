export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));
export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

/** Lower bound: first index with key(item) >= value (sorted arrays). */
export function lowerBound<T>(arr: readonly T[], value: number, key: (x: T) => number): number {
  let lo = 0;
  let hi = arr.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    const item = arr[mid];
    if (item !== undefined && key(item) < value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * Back-pressure for live edits: returns a promise while model commands are
 * still being applied, `null` when the backend is idle (set by core/actions).
 */
let commandGate: () => Promise<void> | null = () => null;
export function setCommandGate(gate: () => Promise<void> | null): void {
  commandGate = gate;
}

/**
 * Throttles `fn` to one call per animation frame (latest args win), and never
 * sends while earlier model commands are still in flight. Without that, a
 * drag that produced updates faster than the backend applied them built a
 * queue, and the preview fell further and further behind the pointer.
 */
export function rafThrottle<A extends unknown[]>(
  fn: (...args: A) => void,
): ((...args: A) => void) & { flush: () => void } {
  let pending: A | null = null;
  let id = 0;
  let waiting = false;
  const fire = (): void => {
    if (!pending) return;
    const a = pending;
    pending = null;
    fn(...a);
  };
  const run = (): void => {
    id = 0;
    if (!pending) return;
    const busy = commandGate();
    if (busy) {
      if (!waiting) {
        waiting = true;
        void busy.then(() => {
          waiting = false;
          // Dispatch immediately once the in-flight command completes instead of
          // waiting an extra animation frame (+16ms latency per drag step).
          if (pending && !id) fire();
        });
      }
      return;
    }
    fire();
  };
  const throttled = (...args: A): void => {
    pending = args;
    if (!id && !waiting) id = requestAnimationFrame(run);
  };
  // End of gesture: send the final value now (commands stay ordered).
  throttled.flush = (): void => {
    if (id) cancelAnimationFrame(id);
    id = 0;
    fire();
  };
  return throttled;
}

export function uuidv7(): string {
  const ms = BigInt(Date.now());
  const rnd = crypto.getRandomValues(new Uint8Array(10));
  const hex = (n: bigint, len: number): string => n.toString(16).padStart(len, '0');
  const r = Array.from(rnd, (b) => b.toString(16).padStart(2, '0')).join('');
  const variant = ((rnd[2] ?? 0) & 0x3f) | 0x80;
  return `${hex(ms >> 16n, 8)}-${hex(ms & 0xffffn, 4)}-7${r.slice(0, 3)}-${variant.toString(16)}${r.slice(6, 8)}-${r.slice(8, 20)}`;
}

export const isMac = false;

/** Upper-cases the first character (`'chipmunk'` → `'Chipmunk'`). */
export const capitalize = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** Last path segment of a native path (handles `/` and Windows `\\`). */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}
