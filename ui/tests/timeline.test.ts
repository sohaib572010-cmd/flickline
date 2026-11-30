import { describe, expect, it } from 'vitest';
import {
  HEADER_W,
  RULER_H,
  dbToFrac,
  fracToDb,
  hitTest,
  layoutTracks,
  rulerStep,
  timeToX,
  visibleRange,
  xToTime,
} from '../src/features/timeline/geometry';
import { collectCandidates, snapEdges, snapTime } from '../src/features/timeline/snapping';
import { FLICKS_PER_SECOND } from '../src/core/time';

const S = FLICKS_PER_SECOND;

describe('timeline geometry', () => {
  it('converts time and x as integer flicks', () => {
    expect(timeToX(2 * S, 100, 50)).toBe(HEADER_W + 150);
    expect(xToTime(HEADER_W + 150, 100, 50)).toBe(2 * S);
    expect(Number.isInteger(xToTime(HEADER_W + 153.7, 73.3, 12.1))).toBe(true);
  });
  it('maps volume dB to timeline rail fractions and back with 0 dB snap', () => {
    expect(fracToDb(dbToFrac(0))).toBe(0);
    expect(fracToDb(dbToFrac(12), false)).toBeCloseTo(12, 1);
    expect(fracToDb(dbToFrac(-24), false)).toBeCloseTo(-24, 1);
    expect(fracToDb(dbToFrac(-60), false)).toBe(-60);
    expect(fracToDb(dbToFrac(20), false)).toBe(20);
    expect(fracToDb(dbToFrac(0.3), true)).toBe(0);
  });
  it('culls with binary search on 1000 clips', () => {
    const clips = Array.from({ length: 1000 }, (_, i) => ({ id: String(i), start: i * 3 * S, duration: 2 * S }));
    const v = visibleRange(clips, 100 * S, 110 * S);
    expect(v.map((c) => c.id)).toEqual(['33', '34', '35', '36']);
    expect(visibleRange(clips, 1 * S, 1.5 * S).map((c) => c.id)).toEqual(['0']);
  });
  it('lays tracks out with the main track near the middle', () => {
    const { tracks } = layoutTracks(
      [
        { id: 't', kind: 'text', isMain: false },
        { id: 'm', kind: 'video', isMain: true },
        { id: 'a', kind: 'audio', isMain: false },
      ],
      400,
      0,
    );
    const main = tracks.find((t) => t.isMain);
    expect(main).toBeDefined();
    expect((main?.y ?? 0) > RULER_H).toBe(true);
    const [top, , bottom] = tracks;
    expect(top && main && bottom && top.y < main.y && main.y < bottom.y).toBe(true);
  });
  it('hit-tests clip bodies, edges, ruler and empty space', () => {
    const tracks = [{ id: 'm', kind: 'video' as const, isMain: true, y: 100, h: 60 }];
    const clips = [{ id: 'c', start: 1 * S, duration: 2 * S }];
    const of = (): typeof clips => clips;
    const x = (t: number): number => timeToX(t * S, 100, 0);
    expect(hitTest(x(2), 120, tracks, of, 100, 0)).toMatchObject({ kind: 'clip', part: 'body' });
    expect(hitTest(x(1) + 2, 120, tracks, of, 100, 0)).toMatchObject({ kind: 'clip', part: 'start' });
    expect(hitTest(x(3) - 2, 120, tracks, of, 100, 0)).toMatchObject({ kind: 'clip', part: 'end' });
    expect(hitTest(x(5), 120, tracks, of, 100, 0)).toMatchObject({ kind: 'track' });
    expect(hitTest(x(2), 10, tracks, of, 100, 0)).toMatchObject({ kind: 'ruler' });
    expect(hitTest(x(2), 50, tracks, of, 100, 0)).toMatchObject({ kind: 'empty', above: true });
  });
  it('picks readable ruler steps', () => {
    expect(rulerStep(10, 30).major).toBe(10);
    expect(rulerStep(100, 30).major).toBe(1);
    // At 3000 px/s a single frame is already ≥ 90 px wide.
    expect(rulerStep(3000, 30).major).toBeCloseTo(1 / 30);
  });
});

describe('snapping', () => {
  it('snaps within threshold and reports the guide', () => {
    const c = collectCandidates({
      playhead: 5 * S,
      clips: [
        { id: 'a', start: 0, duration: 2 * S },
        { id: 'b', start: 10 * S, duration: S, beats: [S / 2] },
      ],
      exclude: new Set(['b']),
      markers: [7 * S],
    });
    expect(c).toContain(7 * S);
    expect(c).not.toContain(10 * S);
    const r = snapTime(5.05 * S, c, 100, 8);
    expect(r).toMatchObject({ time: 5 * S, snapped: true, guide: 5 * S });
    expect(snapTime(5.2 * S, c, 100, 8).snapped).toBe(false);
    // Either edge of a moving clip may snap; nearest wins.
    const m = snapEdges([1.97 * S, 3.97 * S], c, 100, 8);
    expect(m.delta).toBeCloseTo(0.03 * S);
  });
});
