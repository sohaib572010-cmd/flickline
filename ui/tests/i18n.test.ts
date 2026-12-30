// Every text the interface can show has an Arabic version with the same placeholders.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import ar from '../src/core/locales/ar.json';
import arMessages from '../src/core/locales/ar-messages.json';
import en from '../src/core/locales/en.json';
import raw from '../src/core/ipc/catalog.json';
import { arabicMessage, localeOf, translator } from '../src/core/i18n';
import { capitalize } from '../src/core/util';

/** The literal keys of all t() calls. */
function usedKeys(): Set<string> {
  const keys = new Set<string>();
  const files = (dir: string): string[] =>
    readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
      e.isDirectory() ? files(join(dir, e.name)) : /\.tsx?$/.test(e.name) ? [join(dir, e.name)] : [],
    );
  const literal = (a: ts.Expression | undefined): void => {
    if (!a) return;
    if (ts.isStringLiteralLike(a)) keys.add(a.text);
    else if (ts.isConditionalExpression(a)) [a.whenTrue, a.whenFalse].forEach(literal);
  };
  for (const f of files('src')) {
    const kind = f.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
    const walk = (n: ts.Node): void => {
      if (ts.isCallExpression(n) && ts.isIdentifier(n.expression) && /^(t|tr)$/.test(n.expression.text))
        literal(n.arguments[0]);
      ts.forEachChild(n, walk);
    };
    walk(ts.createSourceFile(f, readFileSync(f, 'utf8'), ts.ScriptTarget.Latest, true, kind));
  }
  return keys;
}

const placeholders = (s: string): string =>
  [...s.matchAll(/\{\w*\}/g)]
    .map((m) => m[0])
    .sort()
    .join();
const dict = ar as Record<string, string | Record<string, string>>;

describe('Arabic', () => {
  it('has every text in the source', () => {
    const missing = [...usedKeys()].filter((k) => !(k in dict));
    expect(missing).toEqual([]);
  });
  it('has the names of all effects, looks and presets', () => {
    const names = [
      ...[raw.effects, raw.transitions]
        .flat()
        .flatMap((x) => [
          x.name,
          x.category,
          ...x.params.map((p) => p.name),
          ...x.colors.map((c: { name: string }) => c.name),
        ]),
      ...[raw.filters, raw.sfx, raw.templates].flat().flatMap((x) => [x.name, x.category]),
      ...[raw.textPresets, raw.bubbles, raw.animations].flat().map((x) => x.name),
      ...raw.templates.flatMap((x) => x.layers.map((l) => l.text)),
      ...raw.stickers.map((x) => x.category),
      ...raw.blendModes.map((m) => capitalize(m.replace(/([A-Z])/g, ' $1'))),
      ...raw.voicePresets.map(capitalize),
    ];
    expect([...new Set(names)].filter((n) => !(n in dict))).toEqual([]);
  });
  it('keeps the placeholders', () => {
    const wrong = Object.entries(dict).filter(([k, v]) =>
      typeof v === 'string' ? placeholders(v) !== placeholders(k) : placeholders(v.other ?? '') !== placeholders(k),
    );
    expect(wrong).toEqual([]);
    const count = (s: string): number => s.split('{}').length;
    expect(Object.entries(arMessages).filter(([k, v]) => count(k) !== count(v))).toEqual([]);
  });
  it('has a form for every count', () => {
    const t = translator('ar');
    const seen = [1, 2, 5, 15, 100].map((n) => t('Imported {n} files', { n }));
    expect(new Set(seen).size).toBe(5);
    expect(seen[2]).toContain('5');
    const forms = Object.values(dict).filter((v) => typeof v !== 'string');
    for (const f of forms) expect(Object.keys(f).sort()).toEqual(['few', 'many', 'one', 'other', 'two', 'zero']);
  });
  it('puts what the core reports into words', () => {
    expect(arabicMessage('invalid edit: track is locked')).toBe('تعديل غير ممكن: المسار مقفل');
    expect(arabicMessage('something new')).toBe('something new');
  });
});

describe('English', () => {
  it('uses the key, and its own singular', () => {
    const t = translator('en');
    expect(t('Imported {n} stickers', { n: 1 })).toBe('Imported 1 sticker');
    expect(t('Imported {n} stickers', { n: 3 })).toBe('Imported 3 stickers');
    const used = usedKeys();
    expect(Object.keys(en).filter((k) => !used.has(k))).toEqual([]);
  });
  it('follows the system unless one is chosen', () => {
    expect(localeOf('system', 'ar-EG')).toBe('ar');
    expect(localeOf('system', 'de-DE')).toBe('en');
    expect(localeOf('en', 'ar')).toBe('en');
  });
});
