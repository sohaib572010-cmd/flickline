import { describe, expect, it } from 'vitest';
import { formatSrt, parseCaptions, parseCaptionsWithWarnings } from './captionFiles';
import { charsPerSecond, shifted, spaced, stretched, wrapped } from '../src/core/captions';
import { secondsToFlicks } from '../src/core/time';

describe('caption import', () => {
  it('splits SRT cues missing a blank separator and warns with source lines', () => {
    const src =
      '1\r\n00:00:01,000 --> 00:00:02,500\r\nBonjour.\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nÀ bientôt.\r\n';
    const { cues, warnings } = parseCaptionsWithWarnings(src, 'srt');
    expect(cues).toEqual([
      { start: secondsToFlicks(1), end: secondsToFlicks(2.5), text: 'Bonjour.' },
      { start: secondsToFlicks(3), end: secondsToFlicks(4), text: 'À bientôt.' },
    ]);
    expect(warnings.map((w) => w.lines)).toEqual([[4, 5]]);
    expect(parseCaptions(formatSrt(cues), 'srt')).toEqual(cues);
  });

  it('does not warn on well-formed input or numeric dialogue', () => {
    const ok = '1\n00:00:01,000 --> 00:00:02,000\n42\n\n2\n00:00:03,000 --> 00:00:04,000\nB\n';
    const { cues, warnings } = parseCaptionsWithWarnings(ok, 'srt');
    expect(cues.map((c) => c.text)).toEqual(['42', 'B']);
    expect(warnings).toEqual([]);
  });

  it('handles a missing separator without an index line', () => {
    const src = '00:00:01,000 --> 00:00:02,000\nA\n00:00:03,000 --> 00:00:04,000\nB\n';
    const { cues, warnings } = parseCaptionsWithWarnings(src, 'srt');
    expect(cues.map((c) => c.text)).toEqual(['A', 'B']);
    expect(warnings.map((w) => w.lines)).toEqual([[3]]);
  });
});

describe('caption timing', () => {
  const s = secondsToFlicks;
  const list = [
    { id: 'a', start: s(1), duration: s(2) },
    { id: 'b', start: s(2), duration: s(1) },
  ];
  it('never shifts before zero and keeps distances', () => {
    expect(shifted(list, s(-5)).map((c) => c.start)).toEqual([0, s(1)]);
  });
  it('removes overlaps and leaves the gap', () => {
    expect(spaced(list, s(0.1), 10)[0]?.duration).toBe(s(0.9));
    expect(spaced(list, s(0.1), 10)[1]).toEqual(list[1]);
  });
  it('stretches around the first caption', () => {
    expect(stretched(list, s(5))).toEqual([
      { id: 'a', start: s(1), duration: s(4) },
      { id: 'b', start: s(3), duration: s(2) },
    ]);
  });
  it('breaks lines at words and measures reading speed', () => {
    expect(wrapped('one two\nthree four', 9)).toBe('one two\nthree\nfour');
    expect(charsPerSecond('ten  chars', s(3))).toBeCloseTo(3);
  });
});
