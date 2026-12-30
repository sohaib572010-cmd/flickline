// Keyframe easing, an exact port of `cl_model::anim` (EasePreset::apply,
// cubic_bezier, Interp::apply) so the inspector, timeline and graph panel show
// the same values the renderer uses. Test vectors live in tests/easing.test.ts.
import { t } from './i18n';
import type { EasePreset, Interp } from './ipc/model';

const clamp01 = (t: number): number => Math.min(1, Math.max(0, t));

function outBounce(t: number): number {
  const n1 = 7.5625;
  const d1 = 2.75;
  if (t < 1 / d1) return n1 * t * t;
  if (t < 2 / d1) {
    const u = t - 1.5 / d1;
    return n1 * u * u + 0.75;
  }
  if (t < 2.5 / d1) {
    const u = t - 2.25 / d1;
    return n1 * u * u + 0.9375;
  }
  const u = t - 2.625 / d1;
  return n1 * u * u + 0.984375;
}

export function easePreset(preset: EasePreset, t0: number): number {
  const t = clamp01(t0);
  switch (preset) {
    case 'linear':
      return t;
    case 'easeIn':
    case 'inCubic':
      return t * t * t;
    case 'easeOut':
    case 'outCubic':
      return 1 - (1 - t) ** 3;
    case 'easeInOut':
    case 'inOutCubic':
      return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
    case 'inQuad':
      return t * t;
    case 'outQuad':
      return 1 - (1 - t) * (1 - t);
    case 'inOutQuad':
      return t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
    case 'inExpo':
      return t <= 0 ? 0 : 2 ** (10 * t - 10);
    case 'outExpo':
      return t >= 1 ? 1 : 1 - 2 ** (-10 * t);
    case 'inOutExpo':
      if (t <= 0) return 0;
      if (t >= 1) return 1;
      return t < 0.5 ? 2 ** (20 * t - 10) / 2 : (2 - 2 ** (-20 * t + 10)) / 2;
    case 'inBack': {
      const c1 = 1.70158;
      return (c1 + 1) * t * t * t - c1 * t * t;
    }
    case 'outBack': {
      const c1 = 1.70158;
      const u = t - 1;
      return 1 + (c1 + 1) * u * u * u + c1 * u * u;
    }
    case 'inOutBack': {
      const c2 = 1.70158 * 1.525;
      return t < 0.5
        ? ((2 * t) ** 2 * ((c2 + 1) * 2 * t - c2)) / 2
        : ((2 * t - 2) ** 2 * ((c2 + 1) * (t * 2 - 2) + c2) + 2) / 2;
    }
    case 'outElastic': {
      if (t <= 0 || t >= 1) return t;
      const c4 = (2 * Math.PI) / 3;
      return 2 ** (-10 * t) * Math.sin((t * 10 - 0.75) * c4) + 1;
    }
    case 'outBounce':
      return outBounce(t);
  }
}

/** CSS-style cubic bezier timing function (Newton, then bisection). */
export function cubicBezier(x1In: number, y1: number, x2In: number, y2: number, x: number): number {
  const x1 = clamp01(x1In);
  const x2 = clamp01(x2In);
  const bez = (a: number, b: number, t: number): number => {
    const u = 1 - t;
    return 3 * u * u * t * a + 3 * u * t * t * b + t * t * t;
  };
  const dbez = (a: number, b: number, t: number): number => {
    const u = 1 - t;
    return 3 * u * u * a + 6 * u * t * (b - a) + 3 * t * t * (1 - b);
  };
  let t = x;
  for (let i = 0; i < 8; i++) {
    const err = bez(x1, x2, t) - x;
    if (Math.abs(err) < 1e-6) return bez(y1, y2, t);
    const d = dbez(x1, x2, t);
    if (Math.abs(d) < 1e-6) break;
    t -= err / d;
  }
  let lo = 0;
  let hi = 1;
  t = x;
  for (let i = 0; i < 40; i++) {
    const v = bez(x1, x2, t);
    if (Math.abs(v - x) < 1e-6) break;
    if (v < x) lo = t;
    else hi = t;
    t = (lo + hi) / 2;
  }
  return bez(y1, y2, t);
}

/** Maps segment progress `t` to value progress (hold is handled by the caller). */
export function applyInterp(interp: Interp | undefined | null, t: number): number {
  if (!interp) return t;
  switch (interp.type) {
    case 'hold':
      return 0;
    case 'linear':
      return t;
    case 'ease':
      return easePreset(interp.preset, t);
    case 'bezier':
      return cubicBezier(interp.out.x, interp.out.y, interp.in.x, interp.in.y, t);
  }
}

/** All presets with UI labels (graph panel). */
export const EASE_PRESETS: { id: EasePreset; label: string }[] = [
  { id: 'easeIn', label: t('Ease in') },
  { id: 'easeOut', label: t('Ease out') },
  { id: 'easeInOut', label: t('Ease in-out') },
  { id: 'inQuad', label: t('Quad in') },
  { id: 'outQuad', label: t('Quad out') },
  { id: 'inOutQuad', label: t('Quad in-out') },
  { id: 'inCubic', label: t('Cubic in') },
  { id: 'outCubic', label: t('Cubic out') },
  { id: 'inOutCubic', label: t('Cubic in-out') },
  { id: 'inExpo', label: t('Expo in') },
  { id: 'outExpo', label: t('Expo out') },
  { id: 'inOutExpo', label: t('Expo in-out') },
  { id: 'inBack', label: t('Back in') },
  { id: 'outBack', label: t('Back out') },
  { id: 'inOutBack', label: t('Back in-out') },
  { id: 'outElastic', label: t('Elastic') },
  { id: 'outBounce', label: t('Bounce') },
];

/** An easing by its name in the menus. */
export function interpFromKey(k: string, current?: Interp): Interp {
  if (k === 'linear') return { type: 'linear' };
  if (k === 'hold') return { type: 'hold' };
  if (k === 'bezier')
    return current?.type === 'bezier' ? current : { type: 'bezier', out: { x: 0.42, y: 0 }, in: { x: 0.58, y: 1 } };
  return { type: 'ease', preset: k as EasePreset };
}
