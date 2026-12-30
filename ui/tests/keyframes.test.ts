import { describe, expect, it } from 'vitest';
import { interpFromKey } from '../src/core/easing';
import { interpKey, valueRange } from '../src/features/keyframes/KeyframePanel';
import { animatedProps } from '../src/core/props';
import type { Clip } from '../src/core/ipc/model';

describe('keyframe panel helpers', () => {
  it('round-trips interpolation choices', () => {
    for (const k of ['linear', 'hold', 'outBounce', 'bezier']) expect(interpKey(interpFromKey(k))).toBe(k);
    const custom = { type: 'bezier' as const, out: { x: 0.1, y: 0.2 }, in: { x: 0.3, y: 0.4 } };
    expect(interpFromKey('bezier', custom)).toBe(custom);
    expect(interpKey(undefined)).toBe('linear');
  });
  it('pads value ranges and handles flat curves', () => {
    expect(valueRange([0, 10])).toEqual([-1, 11]);
    const [lo, hi] = valueRange([5, 5]);
    expect(lo).toBeLessThan(5);
    expect(hi).toBeGreaterThan(5);
  });
  it('lists only keyframed properties with readable labels', () => {
    const clip = {
      kind: {
        type: 'media',
        visual: { opacity: { base: 1, keyframes: [{ id: 'a', t: 0, value: 1 }] }, rotation: { base: 0 } },
        effects: [{ params: { speedFactor: { base: 1, keyframes: [{ id: 'b', t: 0, value: 2 }] } } }],
      },
    } as unknown as Clip;
    expect(animatedProps(clip)).toEqual([
      { path: 'kind.visual.opacity', label: 'Opacity', vec: false },
      { path: 'kind.effects.0.params.speedFactor', label: 'Speed Factor', vec: false },
    ]);
  });
});
