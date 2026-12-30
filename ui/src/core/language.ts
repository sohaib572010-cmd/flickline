// Switching the interface language: the page starts again in the other one and
// comes back to the open project.
import { api } from './ipc';
import { LANGUAGE_KEY, isLanguage, locale, localeOf, rtl, storedLanguage } from './i18n';
import { project } from './store/project';

const REOPEN = 'flickline.reopen';

export function applyDirection(): void {
  document.documentElement.lang = locale;
  document.documentElement.dir = rtl ? 'rtl' : 'ltr';
}

/** Remembers the language; true when the page has to start again for it. */
export function rememberLanguage(lang: string): boolean {
  if (!isLanguage(lang)) return false;
  if (lang !== storedLanguage()) localStorage.setItem(LANGUAGE_KEY, lang);
  // Without a place to remember it, starting again would never end.
  return storedLanguage() === lang && localeOf(lang) !== locale;
}

export async function restartInLanguage(): Promise<void> {
  if (project.id) {
    await api().saveProject();
    sessionStorage.setItem(REOPEN, project.id);
  }
  location.reload();
}

/** The project that was open when the language changed, once. */
export function projectToReopen(): string | null {
  const id = sessionStorage.getItem(REOPEN);
  sessionStorage.removeItem(REOPEN);
  return id;
}
