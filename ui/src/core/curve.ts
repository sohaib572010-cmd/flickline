// The curve through a set of points, as the renderer bends it (`curves_view`).
import type { Vec2 } from './ipc/model';

/** `n + 1` values between x = 0 and 1. `around`: a curve over hue, which meets itself at the ends. */
export function sampleCurve(points: readonly Vec2[], n: number, around = false): number[] {
  const p = (around ? [-1, 0, 1].flatMap((turn) => points.map((v) => ({ x: v.x + turn, y: v.y }))) : [...points]).sort(
    (a, b) => a.x - b.x,
  );
  if (p.length < 2) return Array.from({ length: n + 1 }, (_, i) => p[0]?.y ?? (around ? 0.5 : i / n));
  const at = (i: number): Vec2 => p[i] ?? { x: 0, y: 0 };
  const d = p.slice(1).map((b, i) => (b.y - at(i).y) / Math.max(1e-9, b.x - at(i).x));
  const m = p.map((_, i) => {
    const [a, b] = [d[i - 1], d[i]];
    if (a === undefined || b === undefined) return a ?? b ?? 0;
    return a * b <= 0 ? 0 : (a + b) / 2;
  });
  let i = 0;
  return Array.from({ length: n + 1 }, (_, k) => {
    const x = k / n;
    while (i < p.length - 2 && at(i + 1).x <= x) i++;
    const [a, b] = [at(i), at(i + 1)];
    const h = Math.max(1e-9, b.x - a.x);
    const t = Math.min(1, Math.max(0, (x - a.x) / h));
    const [t2, t3] = [t * t, t * t * t];
    const y =
      (2 * t3 - 3 * t2 + 1) * a.y +
      (t3 - 2 * t2 + t) * h * (m[i] ?? 0) +
      (3 * t2 - 2 * t3) * b.y +
      (t3 - t2) * h * (m[i + 1] ?? 0);
    return Math.min(1, Math.max(0, y));
  });
}
