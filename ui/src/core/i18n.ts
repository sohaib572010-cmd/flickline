// Minimal i18n: all UI strings go through t(); `en` is the initial locale.
import en from './locales/en.json';

type Dict = Record<string, string>;
const locales: Record<string, Dict> = { en };
let current: Dict = en;

export function setLocale(code: string): void {
  current = locales[code] ?? en;
}

/** Translates `key`, substituting `{name}` placeholders. Falls back to the key. */
export function t(key: string, vars?: Record<string, string | number>): string {
  let s = current[key] ?? en[key as keyof typeof en] ?? key;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v));
  return s;
}
