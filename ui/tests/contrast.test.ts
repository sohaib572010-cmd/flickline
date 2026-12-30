// Text can be read in both themes (WCAG AA: 4.5 : 1).
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const css = readFileSync('src/styles/tokens.css', 'utf8');
const cut = css.indexOf(":root[data-theme='light']");
const tokens = (part: string): Record<string, string> =>
  Object.fromEntries([...part.matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]])) as Record<
    string,
    string
  >;

const light = (hex: string): number => {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a: string, b: string): number => {
  const [x = 0, y = 0] = [light(a), light(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

describe.each([
  ['dark', tokens(css.slice(0, cut))],
  ['light', tokens(css.slice(cut))],
])('%s theme', (_name, t) => {
  const c = (n: string): string => t[n] ?? '#000000';
  it('has readable text on every surface', () => {
    for (const text of ['text', 'text-2', 'text-3', 'accent-text', 'danger', 'warn', 'ok'])
      for (const on of ['bg', 'panel', 'panel-2', 'well'])
        expect(ratio(c(text), c(on)), `${text} on ${on}`).toBeGreaterThanOrEqual(4.5);
    expect(ratio(c('accent-ink'), c('accent'))).toBeGreaterThanOrEqual(4.5);
  });
  it('has readable names on clips', () => {
    for (const n of Object.keys(t).filter((k) => k.startsWith('clip-') && k !== 'clip-wave'))
      expect(ratio(c('tl-clip-text'), c(n)), n).toBeGreaterThanOrEqual(4.5);
  });
});
