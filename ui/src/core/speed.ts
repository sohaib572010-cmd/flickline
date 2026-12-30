// Speed of a clip: which source time shows at which moment. A port of
// `cl_model::speed`, held to it by `tests/vectors/speed.json`.
import type { MediaClip, Speed, SpeedPoint } from './ipc/model';

export const MIN_RATE = 0.1;
export const MAX_RATE = 100;
const LUT = 1024;

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));

function tangents(xs: number[], ys: number[]): number[] {
  const n = xs.length;
  const at = (a: number[], i: number): number => a[i] ?? 0;
  const d = Array.from(
    { length: n - 1 },
    (_, i) => (at(ys, i + 1) - at(ys, i)) / Math.max(1e-12, at(xs, i + 1) - at(xs, i)),
  );
  const m = Array.from({ length: n }, (_, i) => {
    if (i === 0) return at(d, 0);
    if (i === n - 1) return at(d, n - 2);
    return at(d, i - 1) * at(d, i) <= 0 ? 0 : (at(d, i - 1) + at(d, i)) / 2;
  });
  d.forEach((di, i) => {
    if (Math.abs(di) < 1e-12) {
      m[i] = 0;
      m[i + 1] = 0;
      return;
    }
    const a = at(m, i) / di;
    const b = at(m, i + 1) / di;
    const s = a * a + b * b;
    if (s > 9) {
      const tau = 3 / Math.sqrt(s);
      m[i] = tau * a * di;
      m[i + 1] = tau * b * di;
    }
  });
  return m;
}

/** An evaluated curve: rate and running integral over output progress. */
export class SpeedCurve {
  private readonly xs: number[];
  private readonly ys: number[];
  private readonly ms: number[];
  private readonly sum = new Float64Array(LUT + 1);

  constructor(points: readonly SpeedPoint[]) {
    let pts = points
      .map((p) => [clamp(Math.fround(p.x), 0, 1), clamp(Math.fround(p.y), MIN_RATE, 10)] as [number, number])
      .sort((a, b) => a[0] - b[0]);
    pts = pts.filter((p, i) => i === 0 || Math.abs(p[0] - (pts[i - 1]?.[0] ?? -1)) >= 1e-9);
    const first = pts[0] ?? [0, 1];
    if (pts.length < 2)
      pts = [
        [0, first[1]],
        [1, first[1]],
      ];
    this.xs = pts.map((p) => p[0]);
    this.ys = pts.map((p) => Math.log(p[1]));
    this.ms = tangents(this.xs, this.ys);
    let acc = 0;
    for (let i = 0; i < LUT; i++) {
      const a = i / LUT;
      const b = a + 1 / LUT;
      acc += (1 / LUT / 6) * (this.rate(a) + 4 * this.rate((a + b) / 2) + this.rate(b));
      this.sum[i + 1] = acc;
    }
  }

  rate(progress: number): number {
    const { xs, ys, ms } = this;
    const p = clamp(progress, 0, 1);
    const n = xs.length;
    if (p <= (xs[0] ?? 0)) return Math.exp(ys[0] ?? 0);
    if (p >= (xs[n - 1] ?? 1)) return Math.exp(ys[n - 1] ?? 0);
    let i = 0;
    while (i < n - 2 && (xs[i + 1] ?? 1) <= p) i++;
    const x0 = xs[i] ?? 0;
    const h = (xs[i + 1] ?? 1) - x0;
    const t = (p - x0) / h;
    const t2 = t * t;
    const t3 = t2 * t;
    const v =
      (2 * t3 - 3 * t2 + 1) * (ys[i] ?? 0) +
      (t3 - 2 * t2 + t) * h * (ms[i] ?? 0) +
      (-2 * t3 + 3 * t2) * (ys[i + 1] ?? 0) +
      (t3 - t2) * h * (ms[i + 1] ?? 0);
    return clamp(Math.exp(v), MIN_RATE, 10);
  }

  /** Integral from 0; beyond the ends the rate there holds. */
  integral(p: number): number {
    if (p < 0) return p * this.rate(0);
    if (p > 1) return this.integral(1) + (p - 1) * this.rate(1);
    const f = p * LUT;
    const i = Math.min(LUT - 1, Math.floor(f));
    const a = this.sum[i] ?? 0;
    return a + ((this.sum[i + 1] ?? a) - a) * (f - i);
  }
}

// The store keeps the identity of unchanged point lists, so this is a hit for
// every clip that is only being drawn.
const curves = new WeakMap<object, SpeedCurve>();
function curveOf(points: readonly SpeedPoint[]): SpeedCurve {
  let c = curves.get(points);
  if (!c) curves.set(points, (c = new SpeedCurve(points)));
  return c;
}

/** Source time per timeline time, on average over the clip. */
export function meanRate(s: Speed): number {
  if (s.type === 'constant') return s.rate;
  const [a, b] = s.window;
  const c = curveOf(s.points);
  return b - a < 1e-9 ? c.rate(a) : (c.integral(b) - c.integral(a)) / (b - a);
}

/** Source time used up after `t` of a clip lasting `dur`. */
export function sourceOffset(s: Speed, t: number, dur: number): number {
  if (s.type === 'constant') return t * s.rate;
  if (dur <= 0) return 0;
  const [a, b] = s.window;
  const w = b - a;
  const p = clamp(t / dur, 0, 1);
  const c = curveOf(s.points);
  if (w < 1e-9) return c.rate(a) * p * dur;
  return ((c.integral(a + p * w) - c.integral(a)) * dur) / w;
}

/** Source time shown `local` into a clip lasting `dur`. */
export function sourceTimeAt(
  m: Pick<MediaClip, 'sourceIn' | 'speed' | 'reversed' | 'freeze'>,
  local: number,
  dur: number,
): number {
  if (m.freeze !== null) return m.freeze;
  const off = sourceOffset(m.speed, local, dur);
  return m.reversed ? m.sourceIn + sourceOffset(m.speed, dur, dur) - off : m.sourceIn + off;
}

/** The speed of the part `from..to` of a clip lasting `dur` (it may reach beyond the clip). */
export function speedPart(s: Speed, from: number, to: number, dur: number): Speed {
  if (s.type === 'constant' || dur <= 0) return s;
  const [a, b] = s.window;
  const at = (t: number): number => a + ((b - a) * t) / dur;
  return { ...s, window: [at(from), at(to)] };
}
