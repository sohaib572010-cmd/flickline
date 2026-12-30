// Interface language. The key of a text is its English wording, so the source
// stays readable; a locale maps it to a translation. A text that counts
// something has one form per plural category (Intl.PluralRules, variable `n`).
//
// The language is fixed while the page lives: changing it reloads the page
// (see `core/language.ts`), so `t()` also works in constants of a module.
import en from './locales/en.json';
import ar from './locales/ar.json';
import arMessages from './locales/ar-messages.json';

type Entry = string | Partial<Record<Intl.LDMLPluralRule, string>>;
type Dict = Record<string, Entry>;
export type Language = 'system' | 'en' | 'ar';
type Vars = Record<string, string | number | null | undefined>;

export const LANGUAGE_KEY = 'flickline.lang';

export const isLanguage = (v: unknown): v is Language => v === 'system' || v === 'en' || v === 'ar';

/** The language chosen in the settings, as last seen by this page. */
export function storedLanguage(): Language {
  try {
    const v = localStorage.getItem(LANGUAGE_KEY);
    return isLanguage(v) ? v : 'system';
  } catch {
    return 'system';
  }
}

export function localeOf(lang: Language, system: string = globalThis.navigator?.language ?? 'en'): 'en' | 'ar' {
  return lang === 'system' ? (system.toLowerCase().startsWith('ar') ? 'ar' : 'en') : lang;
}

export type Translate = (key: string, vars?: Vars) => string;

/** A translator for one locale; falls back to English, which is the key. */
export function translator(locale: 'en' | 'ar'): Translate {
  const dict = (locale === 'ar' ? ar : en) as Dict;
  // Digits stay 0–9: timecodes, sizes and values are read next to each other.
  const rules = new Intl.PluralRules(locale === 'ar' ? 'ar-u-nu-latn' : 'en');
  return (key, vars) => {
    const e = dict[key] ?? key;
    let s = typeof e === 'string' ? e : (e[rules.select(Number(vars?.n))] ?? e.other ?? key);
    if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v ?? ''));
    return s;
  };
}

export const locale = localeOf(storedLanguage());
export const rtl = locale === 'ar';
/** Translates `key`, substituting `{name}` placeholders. */
export const t = translator(locale);
/** Keeps a size, path or value with a unit in its left-to-right order inside a right-to-left line. For display only. */
export const ltr = (s: string): string => (rtl && s ? `\u2066${s}\u2069` : s);

/** Texts the Rust side writes, with `{}` where it fills something in. */
const templates = Object.entries(arMessages as Record<string, string>)
  .filter(([k]) => k.includes('{}'))
  // The most specific template wins.
  .sort((a, b) => b[0].length - a[0].length)
  .map(([k, v]) => ({
    re: new RegExp(
      `^${k
        .split('{}')
        .map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
        .join('([\\s\\S]*?)')}$`,
    ),
    to: v,
  }));

export function arabicMessage(text: string): string {
  const whole = (arMessages as Record<string, string>)[text] ?? (ar as Dict)[text];
  if (typeof whole === 'string') return whole;
  for (const { re, to } of templates) {
    const m = re.exec(text);
    if (!m) continue;
    let i = 0;
    return to.replace(/\{\}/g, () => arabicMessage(m[++i] ?? ''));
  }
  return text;
}

/** An error, notice or undo label from the core, in the interface language. */
export function tMessage(e: unknown): string {
  const text = (e instanceof Error ? e.message : String(e)).replace(/^Error: /, '');
  return rtl ? arabicMessage(text) : text;
}
