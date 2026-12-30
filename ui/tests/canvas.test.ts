import { describe, expect, it } from 'vitest';
import type { Clip } from '../src/core/ipc/model';
import { cornersOf, fitBase, fromText, hitLayers, toText, type SceneLayer } from '../src/core/scene';
import {
  anchorOf,
  dragCorner,
  dragEdge,
  rotateAround,
  snapAngle,
  turned,
  type Start,
} from '../src/features/player/gizmoMath';
import { candidates, snapBox } from '../src/features/player/guides';

const start: Start = { cx: 500, cy: 400, w: 200, h: 100, rot: 0, scale: { x: 1, y: 1 } };
const layer = (o: Partial<SceneLayer> = {}): SceneLayer => ({
  clip: {
    kind: { type: 'text', visual: { rotate90: 0, flipH: false, flipV: false } },
  } as unknown as SceneLayer['clip'],
  cx: 100,
  cy: 100,
  w: 200,
  h: 100,
  rot: 0,
  bw: 200,
  bh: 100,
  locked: false,
  ...o,
});

describe('gizmo', () => {
  it('a corner follows the pointer around the centre', () => {
    const p = dragCorner(start, 1, 1, { x: 600, y: 450 }, { x: 700, y: 500 }, false);
    expect(p).toMatchObject({ cx: 500, cy: 400, scale: { x: 2, y: 2 } });
  });
  it('Shift keeps the opposite corner in place, turned pictures too', () => {
    const s = { ...start, rot: 30 };
    const fixed = anchorOf(s, -1, -1);
    const from = anchorOf(s, 1, 1);
    const to = { x: from.x + 60, y: from.y + 80 };
    const p = dragCorner(s, 1, 1, from, to, true);
    const k = p.scale.x;
    const after = anchorOf({ cx: p.cx, cy: p.cy, w: s.w * k, h: s.h * k, rot: p.rot }, -1, -1);
    expect(after.x).toBeCloseTo(fixed.x);
    expect(after.y).toBeCloseTo(fixed.y);
  });
  it('an edge stretches one axis and keeps a mirrored sign', () => {
    const p = dragEdge({ ...start, scale: { x: -1, y: 1 } }, 1, 0, { x: 600, y: 400 }, { x: 650, y: 480 }, false);
    expect(p.scale).toEqual({ x: -1.5, y: 1 });
  });
  it('never collapses', () => {
    const p = dragCorner(start, 1, 1, { x: 600, y: 450 }, { x: 0, y: 0 }, false);
    expect(p.scale.x * start.h).toBeCloseTo(8);
  });
  it('angles', () => {
    expect(turned({ x: 0, y: 0 }, { x: 1, y: 0 }, { x: 0, y: 1 })).toBeCloseTo(90);
    expect(turned({ x: 0, y: 0 }, { x: -1, y: 0.1 }, { x: -1, y: -0.1 })).toBeCloseTo(11.4, 0);
    expect(snapAngle(88, 'snap')).toBe(90);
    expect(snapAngle(88, 'free')).toBe(88);
    expect(snapAngle(52, 'step')).toBe(45);
    expect(rotateAround(start, { x: 500, y: 300 }, 90)).toMatchObject({ rot: 90 });
  });
});

describe('guides', () => {
  const none = { x: null, y: null };
  const c = candidates([], 1000, 800);
  it('snaps the centre, then holds on until pulled away', () => {
    const a = snapBox({ x0: 445, x1: 545, y0: 100, y1: 150 }, c, 6, 10, none);
    expect(a.dx).toBe(5);
    expect(a.lines).toHaveLength(1);
    expect(snapBox({ x0: 442, x1: 542, y0: 100, y1: 150 }, c, 6, 10, a.held).dx).toBe(8);
    expect(snapBox({ x0: 438, x1: 538, y0: 100, y1: 150 }, c, 6, 10, a.held).dx).toBe(0);
  });
  it('snaps edges to other pictures and draws the line through both', () => {
    const o = candidates([{ x0: 200, x1: 300, y0: 600, y1: 700 }], 1000, 800);
    const r = snapBox({ x0: 303, x1: 380, y0: 100, y1: 150 }, o, 6, 10, none);
    expect(r.dx).toBe(-3);
    expect(r.lines[0]).toMatchObject({ axis: 'x', at: 300, from: 100, to: 700 });
  });
});

describe('scene', () => {
  it('hits rotated pictures by their real outline, top first', () => {
    const top = layer({ rot: 90 });
    const below = layer();
    expect(hitLayers([top, below], { x: 100, y: 190 }, 0)).toEqual([top]);
    expect(hitLayers([top, below], { x: 100, y: 100 }, 0)).toEqual([top, below]);
    expect(hitLayers([layer({ locked: true })], { x: 100, y: 100 }, 0)).toEqual([]);
  });
  it('tiny pictures can still be grabbed', () => {
    expect(hitLayers([layer({ w: 2, h: 2 })], { x: 108, y: 100 }, 10)).toHaveLength(1);
  });
  it('quarter turns swap the fitted size', () => {
    const crop = { rect: { x: 0, y: 0, w: 1, h: 1 } };
    expect(fitBase(1920, 1080, crop, 0, 1920, 1080)).toEqual([1920, 1080]);
    expect(fitBase(1920, 1080, crop, 1, 1920, 1080)).toEqual([607.5, 1080]);
  });
  it('corners of a turned box', () => {
    const c = cornersOf(layer({ rot: 90 }))[0];
    expect(c?.x).toBeCloseTo(150);
    expect(c?.y).toBeCloseTo(0);
  });
  it('text points go to the canvas and back through turns, flips and scale', () => {
    for (const rotate90 of [0, 1, 2, 3])
      for (const flipH of [false, true]) {
        const l = layer({
          rot: 25,
          clip: {
            kind: { type: 'text', visual: { rotate90, flipH, flipV: true } },
          } as unknown as Clip as SceneLayer['clip'],
        });
        const scale = { x: 1.5, y: -0.7 };
        const q = toText(l, scale, fromText(l, scale, { x: 31, y: -12 }), (x, y) => ({ x, y }));
        expect(q.x).toBeCloseTo(31);
        expect(q.y).toBeCloseTo(-12);
      }
  });
});
