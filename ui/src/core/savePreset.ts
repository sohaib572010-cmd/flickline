// Saving parts of the project to the user's library.
import { askChoice, askText } from '../components/Prompt';
import { selectedClips } from './actions';
import { clipboardOf } from './copies';
import { floats } from './insert';
import { api } from './ipc';
import type { ClipKind } from './ipc/model';
import { addPreset, type LibKind } from './library';
import type { ClipState } from './store/project';
import { playhead } from './store/playback';
import { t } from './i18n';
import { toast } from './store/ui';

const THUMB = { w: 192, h: 108 };

/** The frame at the playhead, small enough to be kept in the library. */
async function thumbnail(): Promise<string | undefined> {
  const url = api().frameUrl(playhead(), THUMB.w * 2);
  if (!url) return undefined;
  try {
    const pic = await createImageBitmap(await (await fetch(url)).blob());
    const c = document.createElement('canvas');
    c.width = THUMB.w;
    c.height = THUMB.h;
    const k = Math.max(THUMB.w / pic.width, THUMB.h / pic.height);
    c.getContext('2d')?.drawImage(
      pic,
      (THUMB.w - pic.width * k) / 2,
      (THUMB.h - pic.height * k) / 2,
      pic.width * k,
      pic.height * k,
    );
    return c.toDataURL('image/jpeg', 0.8);
  } catch {
    return undefined;
  }
}

/** What can be saved of a clip. */
export function presetParts(c: Pick<ClipState, 'kind'>): { id: LibKind; label: string }[] {
  const k = c.kind;
  if (k.type === 'text' || k.type === 'caption') return [{ id: 'text', label: t('Text style') }];
  const parts: { id: LibKind; label: string }[] = [];
  if (k.type === 'media' || k.type === 'compound' || k.type === 'adjustment')
    parts.push({ id: 'grade', label: t('Color and filter') });
  if ('effects' in k && k.effects?.length) parts.push({ id: 'effects', label: t('Effects') });
  parts.push({ id: 'look', label: t('Whole look') });
  return parts;
}

function dataOf(kind: ClipKind, part: LibKind): unknown {
  const k = kind as Partial<Extract<ClipKind, { type: 'media' }>>;
  const data =
    part === 'grade'
      ? { adjustment: k.adjustment, filter: k.filter ?? null }
      : part === 'effects'
        ? { effects: k.effects }
        : kind;
  return JSON.parse(JSON.stringify(data)) as unknown;
}

/** Asks what to keep of the clip and under which name. */
export async function saveClipPreset(clip: ClipState | undefined = selectedClips()[0]): Promise<void> {
  if (!clip) return;
  const parts = presetParts(clip);
  const part =
    parts.length === 1
      ? parts[0]?.id
      : ((await askChoice(
          t('Save preset'),
          t('What should the preset contain?'),
          parts.map((p) => ({ id: p.id, label: p.label })),
        )) as LibKind | null);
  if (!part) return;
  const name = (await askText(t('Save preset'), clip.name, { label: t('Preset name'), ok: t('Save') }))?.trim();
  if (!name) return;
  addPreset({ name, kind: part, data: dataOf(clip.kind, part), thumb: await thumbnail() });
  toast(t('Saved “{name}” to your presets', { name }));
}

/** Texts, stickers and shapes that can be saved together. */
export const templateClips = (): ClipState[] => selectedClips().filter(floats);

export async function saveTemplate(): Promise<void> {
  const data = clipboardOf(templateClips());
  if (!data) return;
  const name = (
    await askText(t('Save as template'), data.clips[0]?.name ?? '', { label: t('Template name'), ok: t('Save') })
  )?.trim();
  if (!name) return;
  addPreset({ name, kind: 'template', data, thumb: await thumbnail() });
  toast(t('Saved “{name}” to your templates', { name }));
}
