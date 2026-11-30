import { describe, expect, it } from 'vitest';
import {
  FLICKS_PER_SECOND,
  formatRuler,
  formatTimecode,
  frameDuration,
  fromFrames,
  parseTimecode,
  snapToFrame,
} from '../src/core/time';

const f30 = { num: 30, den: 1 };
const f2997 = { num: 30000, den: 1001 };

describe('timecode', () => {
  it('formats and parses non-drop', () => {
    expect(formatTimecode(fromFrames(9 * 30 + 4, f30), f30)).toBe('00:00:09:04');
    expect(parseTimecode('00:00:05:00', f30)).toBe(5 * FLICKS_PER_SECOND);
    expect(parseTimecode('2.5', f30)).toBe(2.5 * FLICKS_PER_SECOND);
    expect(parseTimecode('00:00:05:30', f30)).toBeNull();
    expect(parseTimecode('abc', f30)).toBeNull();
  });
  it('matches Rust drop-frame output', () => {
    expect(formatTimecode(fromFrames(1800, f2997), f2997)).toBe('00:01:00;02');
    expect(formatTimecode(fromFrames(17982, f2997), f2997)).toBe('00:10:00;00');
  });
  it('roundtrips many frames for all rates', () => {
    for (const r of [f30, f2997, { num: 24000, den: 1001 }, { num: 25, den: 1 }, { num: 60000, den: 1001 }]) {
      for (const n of [0, 1, 29, 1799, 1800, 17982, 107892, 123457]) {
        const t = fromFrames(n, r);
        expect(parseTimecode(formatTimecode(t, r), r)).toBe(t);
      }
    }
  });
  it('frame math is exact', () => {
    expect(frameDuration(f2997) * 30000).toBe(FLICKS_PER_SECOND * 1001);
    expect(snapToFrame(frameDuration(f30) / 2 + 1, f30)).toBe(frameDuration(f30));
    expect(formatRuler(70 * FLICKS_PER_SECOND)).toBe('01:10');
  });
});
