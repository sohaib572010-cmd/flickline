// The source monitor: the player shows a file from the media bin. A part of it
// is marked and goes onto the timeline: inserted, over what is there, or at
// the end. Marks are kept with the file.
import { askText } from '../components/Prompt';
import { insertClips, moveHead, run, seekMonitor } from './actions';
import { mediaDuration } from './clips';
import { mediaInsertion } from './insert';
import type { MediaAsset, Subclip, TimeRange, TrackTarget } from './ipc/model';
import { monitorTime, playhead } from './store/playback';
import { clipsOf, fps, mainTrack, project } from './store/project';
import { setUi, toast, ui } from './store/ui';
import { floorToFrame, frameDuration } from './time';
import { t } from './i18n';
import { uuidv7 } from './util';

/** Picture and sound, or one of them. */
export type Tracks = 'both' | 'video' | 'audio';

export const sourceAsset = (): MediaAsset | undefined =>
  ui.sourcePreviewId ? project.media[ui.sourcePreviewId] : undefined;

let startAt = 0;
/** Shows a file in the player, at a time of its own. */
export function openSource(a: MediaAsset, at = 0): void {
  if (ui.sourcePreviewId === a.id) return seekMonitor(at);
  startAt = at;
  setUi({ mediaSelection: [a.id], sourcePreviewId: a.id });
}
/** Where the player starts in the file it turns to. */
export function sourceStart(): number {
  const at = startAt;
  startAt = 0;
  return at;
}

/** Frame rate of what the player shows. */
export const monitorFps = (): { num: number; den: number } => sourceAsset()?.info.fps ?? fps();

/** The marked part, the whole file if there is none. */
export const partOf = (a: MediaAsset): TimeRange => a.marks ?? { start: 0, duration: mediaDuration(a) };

export function setMarks(a: MediaAsset, marks: TimeRange | null): Promise<boolean> {
  return run(
    {
      type: 'batch',
      label: marks ? t('Mark a part') : t('Clear marks'),
      commands: [{ type: 'setMediaProps', ids: [a.id], patch: marks ? { marks } : { clearMarks: true } }],
    },
    true,
  );
}

/** Moves one end of the marked part to `t`; the other end gives way if it must. */
export function withEnd(a: MediaAsset, edge: 'start' | 'end', t: number): TimeRange | null {
  const total = mediaDuration(a);
  const f = frameDuration(a.info.fps ?? fps());
  const { start, duration } = partOf(a);
  const at = Math.max(0, Math.min(total, Math.round(t)));
  const [from, to] =
    edge === 'start'
      ? [Math.min(at, total - f), at >= start + duration ? total : start + duration]
      : [at <= start ? 0 : start, Math.max(at, f)];
  return from <= 0 && to >= total ? null : { start: Math.max(0, from), duration: to - Math.max(0, from) };
}

/** “I” and “O” while a source is shown. The out point includes the shown frame. */
export function markSource(edge: 'start' | 'end'): void {
  const a = sourceAsset();
  if (!a) return;
  const own = monitorFps();
  const t = floorToFrame(monitorTime(), own) + (edge === 'end' ? frameDuration(own) : 0);
  void setMarks(a, withEnd(a, edge, t));
}

/** The shown source, else what is selected in the bin. */
const chosen = (): MediaAsset[] => {
  const a = sourceAsset();
  return a ? [a] : ui.mediaSelection.flatMap((id) => project.media[id] ?? []);
};
export const canPlace = (): boolean => chosen().length > 0;

/**
 * Three-point editing: the marked part goes to the in point of the timeline,
 * or to the playhead. With an in and an out point there it is cut to fit; with
 * an out point only, it ends there.
 */
export async function placeSource(mode: 'insert' | 'overwrite' | 'append', part?: TimeRange): Promise<void> {
  const list = chosen();
  if (!list.length) return;
  const ins = mediaInsertion(list, { ...(part && { part }), tracks: ui.sourceTracks });
  if (!ins?.clips.length) {
    toast(ui.sourceTracks === 'audio' ? t('This file has no sound') : t('This file has no picture'));
    return;
  }
  const pictures = ins.clips.some(
    (c) => c.clip.kind.type === 'media' && !isSound(c.clip.kind.media, c.clip.kind.audioOnly),
  );
  const target: TrackTarget = { type: pictures ? 'main' : 'auto' };
  let at = playhead();
  if (mode === 'append') {
    const main = mainTrack();
    const last = main && clipsOf(main.id).at(-1);
    at = last ? last.start + last.duration : 0;
  } else {
    const [a, b] = [ui.inPoint, ui.outPoint];
    const length = Math.max(...ins.clips.map((c) => c.at + c.clip.duration));
    if (a !== null && b !== null && b > a) {
      at = a;
      ins.clips = ins.clips
        .filter((c) => c.at < b - a)
        .map((c) => ({ at: c.at, clip: { ...c.clip, duration: Math.min(c.clip.duration, b - a - c.at) } }));
    } else if (a !== null) at = a;
    else if (b !== null) at = Math.max(0, b - length);
  }
  const made = await insertClips(ins, { at, target, mode: mode === 'overwrite' ? 'overwrite' : 'insert' });
  if (!made.length) return;
  if (mode !== 'append') setUi({ inPoint: null, outPoint: null });
  // The next part goes behind this one.
  moveHead(at + Math.max(...ins.clips.map((c) => c.at + c.clip.duration)));
}

const isSound = (media: string, audioOnly: boolean): boolean => audioOnly || project.media[media]?.kind === 'audio';

// ---------------------------------------------------------------- subclips

const setSubclips = (a: MediaAsset, subclips: Subclip[], label: string): Promise<boolean> =>
  run({ type: 'batch', label, commands: [{ type: 'setMediaProps', ids: [a.id], patch: { subclips } }] });

export async function makeSubclip(a: MediaAsset | undefined = sourceAsset()): Promise<void> {
  if (!a) return;
  if (!a.marks) {
    toast(t('Mark a part first: I sets its start, O its end'));
    return;
  }
  const range = { ...a.marks };
  const all = a.subclips ?? [];
  const name = (
    await askText(t('New subclip'), `${a.name.replace(/\.[^.]+$/, '')} ${all.length + 1}`, {
      label: t('Name'),
      ok: t('Create'),
    })
  )?.trim();
  if (name) await setSubclips(a, [...all, { id: uuidv7(), name, range }], t('New subclip'));
}

export async function renameSubclip(a: MediaAsset, s: Subclip): Promise<void> {
  const name = (await askText(t('Rename subclip'), s.name, { ok: t('Rename') }))?.trim();
  if (name)
    await setSubclips(
      a,
      (a.subclips ?? []).map((x) => (x.id === s.id ? { ...x, name } : x)),
      t('Rename subclip'),
    );
}

export const removeSubclip = (a: MediaAsset, s: Subclip): Promise<boolean> =>
  setSubclips(
    a,
    (a.subclips ?? []).filter((x) => x.id !== s.id),
    t('Remove subclip'),
  );
