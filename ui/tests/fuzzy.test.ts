import { describe, expect, it } from 'vitest';
import { score } from '../src/core/fuzzy';

const best = (q: string, titles: string[]): string | undefined =>
  titles
    .map((t) => ({ t, s: score(q, t) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s)[0]?.t;

describe('palette search', () => {
  it('prefers whole words and beginnings', () => {
    expect(best('split', ['Unsplit clips', 'Split', 'Split at playhead'])).toBe('Split');
    expect(best('exp', ['Add exposure', 'Export', 'Expand'])).toBe('Export');
  });
  it('accepts words in any order and letters in order', () => {
    expect(score('clip delete', 'Delete the clip')).toBeGreaterThan(0);
    expect(score('gblr', 'Gaussian blur')).toBeGreaterThan(0);
    expect(score('xyz', 'Gaussian blur')).toBe(0);
  });
  it('uses the extra words, below the title', () => {
    expect(score('timeline', 'Zoom in', 'Timeline')).toBeGreaterThan(0);
    expect(score('timeline', 'Timeline up')).toBeGreaterThan(score('timeline', 'Zoom in', 'Timeline'));
  });
});
