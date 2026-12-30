// Typing as live edits: every keystroke is shown at once, and a pause ends an
// undo step (a short one after a word, a longer one inside it).
import { beginLive, type LiveEdit } from './live';
import { t } from './i18n';
import { patchAll } from './path';

const IDLE_MS = 1000;
const WORD_MS = 300;

export interface Typing {
  /**
   * The whole text now; `caret` = where the last change ended, `more` = other
   * properties that changed with it (dotted path → value).
   */
  input(text: string, caret?: number, more?: Record<string, unknown>): void;
  /** An input method is composing: never split the step in the middle. */
  composing(on: boolean): void;
  /** Ends the current undo step; typing can go on. */
  flush(): void;
  /** Ends typing. */
  finish(): void;
}

export function startTyping(clip: string, path: string, label = t('Edit text')): Typing {
  let edit: LiveEdit | null = null;
  let composing = false;
  let last: string | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const flush = (): void => {
    clearTimeout(timer);
    const e = edit;
    edit = null;
    void e?.commit();
  };
  const arm = (ms: number): void => {
    clearTimeout(timer);
    if (!composing) timer = setTimeout(flush, ms);
  };
  return {
    input(text, caret = text.length, more = {}) {
      if (text === last && !Object.keys(more).length) {
        if (edit) arm(WORD_MS);
        return;
      }
      last = text;
      if (!edit || edit.closed) edit = beginLive(label, { kind: 'text' });
      const values = { ...more, [path]: text };
      edit.update([{ type: 'setClipProps', id: clip, patch: patchAll(values) }], { overrides: { [clip]: values } });
      arm(/[\s\p{P}]/u.test(text.charAt(caret - 1)) ? WORD_MS : IDLE_MS);
    },
    composing(on) {
      composing = on;
      if (on) clearTimeout(timer);
      else if (edit) arm(IDLE_MS);
    },
    flush,
    finish: flush,
  };
}
