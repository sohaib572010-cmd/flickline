// Colour work across clips: copying a grade, versions A/B/C, white balance and
// matching to another frame.
import { createSignal } from 'solid-js';
import { attrMask } from './clips';
import { copyAttributes, pasteAttributes, run } from './actions';
import { pickPlace } from './color';
import { api } from './ipc';
import type { FittedGrade } from './ipc/backend';
import type { Clip, ColorAdjust, FilterInstance, Grade } from './ipc/model';
import { mergeSteps } from './live';
import { replacing } from './path';
import { animStep, runStep } from './props';
import { project } from './store/project';
import { playhead } from './store/playback';
import { t } from './i18n';
import { toast, ui } from './store/ui';

export function copyGrade(): void {
  copyAttributes();
}
export async function pasteGrade(): Promise<void> {
  if (ui.clipboard?.kind !== 'attributes') toast(t('Copy the color of a clip first'));
  else await pasteAttributes({ ...attrMask(false), adjustment: true, filter: true });
}

export const VERSIONS = ['A', 'B', 'C'] as const;

export const activeVersion = (c: Clip): number => c.grades?.active ?? 0;
/** Whether something was stored for that version. */
export const hasVersion = (c: Clip, i: number): boolean => i === activeVersion(c) || !!c.grades?.stored[i];

/** Puts another version of the colour into use; a new one starts as a copy of the current. */
export async function useVersion(c: Clip, i: number): Promise<void> {
  const k = c.kind as { adjustment?: ColorAdjust; filter?: FilterInstance | null };
  if (i === activeVersion(c) || !k.adjustment) return;
  const now: Grade = { adjustment: k.adjustment, filter: k.filter ?? null };
  const next = c.grades?.stored[i] ?? now;
  const stored = [0, 1, 2].map((n) => (n === activeVersion(c) ? now : n === i ? null : (c.grades?.stored[n] ?? null)));
  await run(
    {
      type: 'setClipProps',
      id: c.id,
      patch: {
        grades: { active: i, stored },
        kind: {
          adjustment: replacing(k.adjustment, next.adjustment),
          ...(c.kind.type !== 'adjustment' && { filter: replacing(k.filter, next.filter ?? null) }),
        },
      },
    },
    true,
  );
}

const [reference, setReference] = createSignal<number | null>(null);
/** Timeline time of the frame other clips are matched to. */
export { reference, setReference };

async function put(c: Clip, base: string, g: FittedGrade, label: string): Promise<void> {
  const at = playhead();
  const values = Object.entries(g).filter((x): x is [string, number] => typeof x[1] === 'number');
  await runStep(label, mergeSteps(...values.map(([k, v]) => animStep(c, `${base}.${k}`, Math.round(v * 10) / 10, at))));
}

/** The playhead moved into the clip, so that there is a picture to measure. */
const inside = (c: Clip): number => Math.max(c.start, Math.min(c.start + c.duration - 1, playhead()));

/** Waits for a click on something grey or white and makes it neutral. */
export async function pickWhite(c: Clip, base: string): Promise<void> {
  toast(t('Click something in the player that should be grey or white'));
  const p = await pickPlace();
  const clip = project.clips[c.id];
  if (!p || !clip) return;
  try {
    await put(clip, base, await api().fitGrade(c.id, inside(clip), { type: 'neutral', ...p.at }), t('White balance'));
  } catch (e) {
    toast(String(e), 'error');
  }
}

export async function matchToReference(c: Clip, base: string): Promise<void> {
  const time = reference();
  if (time === null) return;
  try {
    await put(c, base, await api().fitGrade(c.id, inside(c), { type: 'frame', time }), t('Match color'));
  } catch (e) {
    toast(String(e), 'error');
  }
}
