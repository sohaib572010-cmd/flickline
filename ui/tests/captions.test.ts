import { describe, expect, it } from 'vitest';
import { formatSrt, parseCaptions, parseCaptionsWithWarnings } from '../src/core/captions';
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
