// The media bin: which files it shows, folders and the selection.
import { askConfirm, askText } from '../../components/Prompt';
import type { MenuItem } from '../../components/Controls';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { Bin, MediaAsset } from '../../core/ipc/model';
import { pref } from '../../core/library';
import { makeSubclip, setMarks } from '../../core/source';
import { isMediaUsed, project } from '../../core/store/project';
import { setUi, toast, ui } from '../../core/store/ui';
import { uuidv7 } from '../../core/util';
import { LABEL_COLORS } from '../timeline/labels';
import { t } from '../../core/i18n';
import { matches } from './common';

export const SORTS = {
  date: t('Date added'),
  name: t('Name'),
  duration: t('Duration'),
  type: 'Type',
  size: t('File size'),
} as const;
export type SortId = keyof typeof SORTS;

export const FILTERS = {
  all: t('Everything'),
  video: t('Video'),
  audio: t('Audio'),
  image: t('Images'),
  used: t('Used'),
  unused: t('Not used'),
  missing: t('Missing'),
} as const;
/** One of `FILTERS`, or `label:<colour>`. */
export type FilterId = string;

export function passes(m: MediaAsset, f: FilterId): boolean {
  if (f.startsWith('label:')) return m.label === f.slice(6);
  switch (f) {
    case 'video':
    case 'audio':
      return m.kind === f;
    case 'image':
      return m.kind === 'image' || m.kind === 'animatedImage';
    case 'used':
      return isMediaUsed(m.id);
    case 'unused':
      return !isMediaUsed(m.id);
    case 'missing':
      return m.status !== 'ok';
    default:
      return true;
  }
}

export function sortMedia(list: MediaAsset[], by: string, down: boolean): MediaAsset[] {
  const cmp: Record<string, (a: MediaAsset, b: MediaAsset) => number> = {
    name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }),
    duration: (a, b) => a.info.duration - b.info.duration,
    type: (a, b) => a.kind.localeCompare(b.kind),
    size: (a, b) => a.info.fileSize - b.info.fileSize,
  };
  const f = cmp[by];
  const out = f ? [...list].sort(f) : [...list];
  return down ? out.reverse() : out;
}

/** What the bin shows: the open folder, or the hits of a search in all of them. */
export function shownMedia(query: string, filter: FilterId): MediaAsset[] {
  const all = project.mediaOrder.flatMap((id) => project.media[id] ?? []);
  const q = query.trim();
  const everywhere = !!q || filter !== 'all';
  const known = new Set(project.bins.map((b) => b.id));
  const list = all.filter(
    (m) =>
      passes(m, filter) && (everywhere ? matches(q, m.name) : (m.bin && known.has(m.bin) ? m.bin : null) === openBin()),
  );
  return sortMedia(list, pref('media.sort', 'date'), pref('media.down', '') === '1');
}

// ---------------------------------------------------------------- folders

/** The folder that is open, `null` at the top or when it no longer exists. */
export const openBin = (): string | null => project.bins.find((b) => b.id === ui.mediaBin)?.id ?? null;
export const childrenOf = (parent: string | null): Bin[] =>
  project.bins
    .filter((b) => (b.parent ?? null) === parent)
    .sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));

/** The way from the top to the open folder. */
export function crumbs(): Bin[] {
  const out: Bin[] = [];
  for (let id = openBin(); id && out.length < 32;) {
    const b = project.bins.find((x) => x.id === id);
    if (!b) break;
    out.unshift(b);
    id = b.parent ?? null;
  }
  return out;
}

export function goBin(id: string | null): void {
  setUi({ mediaBin: id, mediaSelection: [], sourcePreviewId: null });
}

export const moveToBin = (ids: string[], bin: string | null): Promise<boolean> =>
  A.run({ type: 'setMediaProps', ids, patch: { bin: bin ?? '' } });

export async function newBin(ids: string[] = []): Promise<void> {
  const name = (await askText(t('New folder'), t('New folder'), { label: t('Folder name'), ok: t('Create') }))?.trim();
  if (!name) return;
  const id = uuidv7();
  const ok = await A.run({ type: 'setBins', bins: [...project.bins, { id, name, parent: openBin() }] });
  if (ok && ids.length) await moveToBin(ids, id);
}

export async function renameBin(b: Bin): Promise<void> {
  const name = (await askText(t('Rename folder'), b.name, { ok: t('Rename') }))?.trim();
  if (name) await A.run({ type: 'setBins', bins: project.bins.map((x) => (x.id === b.id ? { ...x, name } : x)) });
}

/** Removes a folder; what lies in it moves one level up. */
export async function removeBin(b: Bin): Promise<void> {
  const parent = b.parent ?? null;
  const inside = Object.values(project.media).flatMap((m) => (m.bin === b.id ? m.id : []));
  await A.run({
    type: 'batch',
    label: t('Remove folder'),
    commands: [
      ...(inside.length ? [{ type: 'setMediaProps' as const, ids: inside, patch: { bin: parent ?? '' } }] : []),
      {
        type: 'setBins',
        bins: project.bins.filter((x) => x.id !== b.id).map((x) => (x.parent === b.id ? { ...x, parent } : x)),
      },
    ],
  });
  if (ui.mediaBin === b.id) setUi('mediaBin', parent);
}

// ---------------------------------------------------------------- files

/** Plain click: show the source (again: close it), Ctrl: add to the selection, Shift: range. */
export function clickMedia(e: MouseEvent, id: string, order: string[]): void {
  const sel = ui.mediaSelection;
  if (e.ctrlKey || e.metaKey) {
    setUi('mediaSelection', sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id]);
    return;
  }
  if (e.shiftKey && sel.length) {
    const anchor = order.indexOf(sel[sel.length - 1] ?? id);
    const at = order.indexOf(id);
    if (anchor >= 0 && at >= 0) {
      setUi('mediaSelection', order.slice(Math.min(anchor, at), Math.max(anchor, at) + 1));
      return;
    }
  }
  if (ui.sourcePreviewId === id) clearMedia();
  else setUi({ mediaSelection: [id], sourcePreviewId: id });
}

export function clearMedia(): void {
  setUi({ mediaSelection: [], sourcePreviewId: null });
}

export function addNow(m: MediaAsset): void {
  setUi('sourcePreviewId', null);
  void A.addMedia(m);
}

async function rename(m: MediaAsset): Promise<void> {
  const name = (await askText(t('Rename'), m.name, { ok: t('Rename') }))?.trim();
  if (name) await A.run({ type: 'setMediaProps', ids: [m.id], patch: { name } });
}

const EXT: Record<MediaAsset['kind'], string[]> = {
  video: ['mp4', 'mov', 'mkv', 'webm', 'avi', 'm4v', 'mts', 'm2ts', 'ts', 'mpg', 'mpeg', 'wmv', 'flv', '3gp'],
  audio: ['mp3', 'wav', 'm4a', 'aac', 'ogg', 'opus', 'flac', 'wma', 'aiff', 'aif'],
  image: ['png', 'jpg', 'jpeg', 'webp', 'bmp', 'tif', 'tiff', 'avif'],
  animatedImage: ['gif', 'webp', 'apng', 'png'],
};

/** Puts another file in the place of this one, in every clip that uses it. */
async function replace(m: MediaAsset): Promise<void> {
  const path = await api().pickFile(t('Replace {name}', { name: m.name }), EXT[m.kind]);
  if (!path) return;
  if (
    isMediaUsed(m.id) &&
    !(await askConfirm(t('Replace footage'), t('All clips that use this file will show the new one.'), {
      ok: t('Replace'),
    }))
  )
    return;
  try {
    const now = await api().relinkMedia(m.id, path);
    toast(t('Now using {name}', { name: now.name }));
  } catch (e) {
    toast(String(e), 'error');
  }
}

async function asSticker(m: MediaAsset): Promise<void> {
  try {
    const added = await api().addStickers([m.path]);
    toast(
      added.length
        ? t('{name} is now in your stickers', { name: m.name })
        : t('This picture cannot be used as a sticker'),
    );
  } catch (e) {
    toast(String(e), 'error');
  }
}

const SEP: MenuItem = { separator: true };

export function mediaMenu(m: MediaAsset, showInfo: () => void): MenuItem[] {
  const ids = ui.mediaSelection.includes(m.id) ? ui.mediaSelection : [m.id];
  const many = ids.length > 1;
  const setLabel = (label: string): void => void A.run({ type: 'setMediaProps', ids, patch: { label } });
  const image = m.kind === 'image' || m.kind === 'animatedImage';
  const folders = (parent: string | null, depth: number): MenuItem[] =>
    childrenOf(parent).flatMap((b) => [
      {
        label: `${'\u2003'.repeat(depth)}${b.name}`,
        checked: ids.every((id) => project.media[id]?.bin === b.id),
        action: () => void moveToBin(ids, b.id),
      },
      ...(depth < 8 ? folders(b.id, depth + 1) : []),
    ]);
  return [
    {
      label: ui.sourcePreviewId === m.id ? t('Close source') : t('Show source'),
      action: () =>
        ui.sourcePreviewId === m.id ? clearMedia() : setUi({ mediaSelection: [m.id], sourcePreviewId: m.id }),
    },
    {
      label: many ? t('Add {n} files to timeline', { n: ids.length }) : t('Add to timeline'),
      action: () => void A.addMedia(ids.flatMap((id) => project.media[id] ?? [])),
    },
    ...(m.marks
      ? [
          { label: t('New subclip from the marked part…'), disabled: many, action: () => void makeSubclip(m) },
          { label: t('Clear marks'), disabled: many, action: () => void setMarks(m, null) },
        ]
      : []),
    SEP,
    { label: t('Rename…'), disabled: many, action: () => void rename(m) },
    {
      label: t('Label'),
      submenu: [
        { label: t('None'), checked: !m.label, action: () => setLabel('') },
        ...LABEL_COLORS.map((c) => ({ label: c.name, checked: m.label === c.value, action: () => setLabel(c.value) })),
      ],
    },
    {
      label: t('Move to folder'),
      submenu: [
        { label: t('Top level'), checked: !m.bin, action: () => void moveToBin(ids, null) },
        ...folders(null, 0),
        SEP,
        { label: t('New folder…'), action: () => void newBin(ids) },
      ],
    },
    { label: t('Replace footage…'), disabled: many, action: () => void replace(m) },
    ...(image ? [{ label: t('Add as sticker'), disabled: many, action: () => void asSticker(m) }] : []),
    {
      label: t('Create proxy'),
      disabled: m.kind !== 'video',
      action: () => (api().generateProxy(m.id), toast(t('Making a proxy for {name}', { name: m.name }))),
    },
    {
      label: t('Extract audio'),
      disabled: m.kind !== 'video' || !m.info.hasAudio,
      action: () => void A.extractAudio(m.id),
    },
    SEP,
    { label: t('Reveal in file manager'), action: () => void api().revealInFolder(m.path) },
    { label: t('Find missing files…'), disabled: m.status === 'ok', action: () => setUi('dialog', 'relink') },
    { label: t('Properties'), disabled: many, action: showInfo },
    SEP,
    {
      label: many ? t('Remove {n} files', { n: ids.length }) : t('Remove'),
      shortcut: t('Delete'),
      action: () => void A.removeMedia(ids),
    },
  ];
}
