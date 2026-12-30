import { describe, expect, it } from 'vitest';
import { replacing } from '../src/core/path';
import { panZoomProps } from '../src/core/panZoom';
import { newMediaClip } from '../src/core/clips';
import type { MediaAsset } from '../src/core/ipc/model';

/** RFC 7386, as the engine merges patches. */
function merge(a: unknown, p: unknown): unknown {
  if (!p || typeof p !== 'object' || Array.isArray(p)) return p;
  const out: Record<string, unknown> = a && typeof a === 'object' && !Array.isArray(a) ? { ...a } : {};
  for (const [k, v] of Object.entries(p)) {
    if (v === null) delete out[k];
    else out[k] = merge(out[k], v);
  }
  return out;
}

describe('replacing', () => {
  it('leaves nothing of the old value behind', () => {
    const now = { a: { base: 1, keyframes: [1] }, curves: { luma: [1], hueHue: [2] }, gone: 1 };
    const next = { a: { base: 2 }, curves: { luma: [] }, extra: { x: 1 } };
    expect(merge(now, replacing(now, next))).toEqual(next);
  });
  it('takes values that are not objects as they are', () => {
    expect(replacing({ a: 1 }, null)).toBe(null);
    expect(replacing(null, { a: 1 })).toEqual({ a: 1 });
  });
});

describe('pan and zoom', () => {
  const clip = (): ReturnType<typeof newMediaClip> =>
    newMediaClip({ id: 'm', name: 'm', kind: 'image', info: { duration: 0 } } as MediaAsset);
  type Keys = { t: number; value: { x: number; y: number } }[];

  it('covers the canvas while it moves', () => {
    const c = clip();
    const fit = { w: 1, h: 0.75 };
    const p = panZoomProps(c, 'left', 0.2, fit);
    const scale = (p['kind.visual.scale.keyframes'] as Keys)[0]?.value.x ?? 0;
    const pos = p['kind.visual.position.keyframes'] as Keys;
    expect(pos.map((k) => k.t)).toEqual([0, c.duration]);
    for (const k of pos) {
      // Half the picture minus its offset still reaches the edge (-1 to 1).
      expect(scale * fit.w - Math.abs(k.value.x)).toBeGreaterThanOrEqual(1 - 1e-9);
      expect(scale * fit.h).toBeGreaterThanOrEqual(1 - 1e-9);
    }
    expect(pos[0]?.value.x).toBeGreaterThan(pos[1]?.value.x ?? 0);
  });
  it('is taken back by “None”', () => {
    expect(panZoomProps(clip(), 'none', 0.2, { w: 1, h: 1 })).toEqual({
      'kind.visual.position.keyframes': [],
      'kind.visual.scale.keyframes': [],
    });
  });
});
