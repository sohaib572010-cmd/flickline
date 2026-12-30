import { describe, expect, it } from 'vitest';
import { FLICKS_PER_SECOND as S } from '../src/core/time';
import { layoutTracks, rowH, wheelDelta, type LayoutTrack } from '../src/features/timeline/geometry';
import { laneAt } from '../src/features/timeline/gestures/move';
import { shownPreview, shownProject, Glide } from '../src/features/timeline/shown';
import { Snapper } from '../src/features/timeline/snapping';
import type { Preview } from '../src/core/live';
import type { ProjectState } from '../src/core/store/project';

describe('Snapper', () => {
  const s = (): Snapper => new Snapper([0, 5, 10].map((t) => ({ t: t * S, label: String(t) })));
  it('takes the nearest target of any edge', () => {
    const r = s().snap([4.9 * S, 9.95 * S], 100, 12);
    expect(r.at?.label).toBe('10');
    expect(r.delta / S).toBeCloseTo(0.05);
    expect(s().snap([4 * S], 100, 12)).toEqual({ delta: 0, at: null });
  });
  it('holds a caught edge a little longer than it takes to catch it', () => {
    const x = s();
    expect(x.snap([5.15 * S], 100, 10).at).toBeNull();
    expect(x.snap([5.05 * S], 100, 10).at?.label).toBe('5');
    expect(x.snap([5.13 * S], 100, 10).at?.label).toBe('5');
    expect(x.snap([5.17 * S], 100, 10).at).toBeNull();
    expect(x.snap([5.13 * S], 100, 10).at).toBeNull();
  });
});

describe('layout', () => {
  const tracks = [
    { id: 't', kind: 'text' as const, isMain: false, height: 60, lanes: 2 },
    { id: 'm', kind: 'video' as const, isMain: true },
    { id: 'a', kind: 'audio' as const, isMain: false, height: 5 },
  ];
  it('uses stored heights within limits and makes room for keyframe lanes', () => {
    const [t, m, a] = layoutTracks(tracks, 2000, 0).tracks as [LayoutTrack, LayoutTrack, LayoutTrack];
    expect(t.h).toBe(60);
    expect(rowH(t)).toBe(96);
    expect(m.y - t.y).toBeGreaterThanOrEqual(96);
    expect(a.h).toBe(24);
  });
  it('normalises wheel units', () => {
    const page = { w: 800, h: 300 };
    expect(wheelDelta({ deltaX: 0, deltaY: 3, deltaMode: 1 }, page)).toEqual({ x: 0, y: 48 });
    expect(wheelDelta({ deltaX: 1, deltaY: 1, deltaMode: 2 }, page)).toEqual({ x: 800, y: 300 });
    expect(wheelDelta({ deltaX: 5, deltaY: -7, deltaMode: 0 }, page)).toEqual({ x: 5, y: -7 });
  });
  it('never offers a lane of another kind', () => {
    const rows = layoutTracks(tracks, 600, 0).tracks;
    for (let y = 0; y < 600; y += 3) {
      const l = laneAt(rows, y, 'audio');
      if (l?.row) expect(l.row.kind).toBe('audio');
    }
  });
});

describe('what the timeline shows', () => {
  const clip = (id: string, start: number): object => ({
    id,
    start,
    duration: S,
    trackId: 'm',
    kind: { type: 'text' },
  });
  const project = {
    tracks: { m: { id: 'm', clipIds: ['a', 'b', 'c'] } },
    clips: { a: clip('a', 0), b: clip('b', S), c: clip('c', 2 * S) },
  } as unknown as ProjectState;
  it('lists a track in order', () => {
    expect(
      shownProject(project)
        .clips('m')
        .map((c) => c.id),
    ).toEqual(['a', 'b', 'c']);
  });
  it('shows moved, removed and new clips of a gesture', () => {
    const p = {
      placements: new Map([
        ['a', { id: 'a', track: 'm', start: 2 * S, duration: S }],
        ['c', { id: 'c', track: 'new', start: 0, duration: S }],
      ]),
      changed: new Map(),
      removed: new Set(['b']),
      tracks: [
        { id: 'new', kind: 'text', isMain: false },
        { id: 'm', kind: 'video', isMain: true },
      ],
    } as unknown as Preview;
    const rows = layoutTracks([{ id: 'm', kind: 'video', isMain: true }], 400, 0).tracks;
    const v = shownPreview(project, p, rows);
    expect(v.clips('m').map((c) => [c.id, c.start])).toEqual([['a', 2 * S]]);
    expect(v.clips('new').map((c) => c.id)).toEqual(['c']);
    expect(v.clip('b')).toBeUndefined();
    expect(v.extra.map((r) => r.id)).toEqual(['new']);
    expect(v.extra[0]?.y).toBeLessThan(rows[0]?.y ?? 0);
  });
  it('glides only while enabled, and arrives', () => {
    const g = new Glide();
    expect(g.at('a', 0, 0, false)).toBe(0);
    expect(g.at('a', 100, 10, false)).toBe(100);
    g.enabled = true;
    expect(g.at('a', 200, 20, false)).toBe(100);
    expect(g.busy).toBe(true);
    const mid = g.at('a', 200, 60, false);
    expect(mid).toBeGreaterThan(100);
    expect(mid).toBeLessThan(200);
    expect(g.at('a', 200, 120, false)).toBe(200);
    expect(g.at('a', 0, 130, true)).toBe(0);
  });
});
