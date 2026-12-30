// The context menu of a property row: copying values and keyframes between
// properties and clips.
import { createSignal } from 'solid-js';
import type { MenuItem } from '../../components/Controls';
import type { Clip, Command, Vec2 } from '../../core/ipc/model';
import { liveValue } from '../../core/live';
import {
  getPath,
  freshKeys,
  runStep,
  setAnimAll,
  setPropAll,
  shownF,
  shownV,
  targets,
  type AnimF,
  type AnimV,
} from '../../core/props';
import { t } from '../../core/i18n';
import { patchAt } from '../../core/path';

type Keys = NonNullable<AnimF['keyframes']> | NonNullable<AnimV['keyframes']>;

const [value, setValue] = createSignal<unknown>(undefined);
const [keys, setKeys] = createSignal<Keys | null>(null);

/** Two values that can stand in for each other. */
const shape = (v: unknown): string =>
  v && typeof v === 'object' ? Object.keys(v).sort().join() : v === null ? 'none' : typeof v;

const isAnim = (v: unknown): v is AnimF | AnimV => !!v && typeof v === 'object' && 'base' in v;

export function rowMenu(c: Clip, path: string, reset?: () => void): MenuItem[] {
  const raw = getPath(c, path);
  const anim = isAnim(raw) ? raw : null;
  const now: unknown = anim ? (typeof anim.base === 'number' ? shownF(c, path) : shownV(c, path)) : liveValue(c, path);
  const initialCopied = value();
  const initialHeld = keys();
  const own = anim?.keyframes ?? [];
  const write = (label: string, f: (x: Clip) => unknown): void =>
    void runStep(label, {
      commands: targets(c, path).map((x): Command => ({ type: 'setClipProps', id: x.id, patch: patchAt(path, f(x)) })),
    });
  return [
    {
      label: t('Copy value'),
      disabled: now === undefined,
      action: () => setValue(JSON.parse(JSON.stringify(now)) as unknown),
    },
    {
      label: t('Paste value'),
      disabled: initialCopied === undefined || shape(initialCopied) !== shape(now),
      action: () =>
        void (anim ? setAnimAll(c, path, initialCopied as number | Vec2) : setPropAll(c, path, initialCopied)),
    },
    ...(reset ? [{ label: t('Reset'), action: reset }] : []),
    ...(anim
      ? [
          { separator: true },
          {
            label: t('Copy keyframes'),
            disabled: !own.length,
            action: () => setKeys(JSON.parse(JSON.stringify(own)) as Keys),
          },
          {
            label: t('Paste keyframes'),
            disabled: !initialHeld?.length || shape(initialHeld[0]?.value) !== shape(anim.base),
            action: () =>
              initialHeld &&
              write(t('Paste keyframes'), (x) => ({
                keyframes: freshKeys(x, initialHeld as { id: string; t: number }[]),
              })),
          },
          {
            label: t('Clear keyframes'),
            disabled: !own.length,
            action: () =>
              write(t('Clear keyframes'), (x) => ({
                base: typeof anim.base === 'number' ? shownF(x, path) : shownV(x, path),
                keyframes: [],
              })),
          },
        ]
      : []),
  ];
}
