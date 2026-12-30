// Editing actions shared by shortcuts, menus, toolbars and context menus.
export { applyExternalPatch, pruneSelection, settled } from './sync';
import { api } from './ipc';
import type {
  ApplyResult,
  AttrMask,
  Clip,
  ClipKind,
  Command,
  Interp,
  KfValue,
  MediaAsset,
  MulticamGroup,
  PlaceMode,
  TimeRange,
  TrackTarget,
  VisualProps,
} from './ipc/model';
import type { SmartEdit } from './ipc/backend';
import { clipsOf, collectMedia, duration, fps, mainTrack, project, trackList, type ClipState } from './store/project';
import { select, setUi, toast, ui } from './store/ui';
import { clockNow, freezeForPause, monitorTime, parkPlayhead, playhead, playing, setPlayhead } from './store/playback';
import { FLICKS_PER_SECOND, floorToFrame, frameDuration, secondsToFlicks } from './time';
import { getPath } from './path';
import { meanRate } from './speed';
import { syncOffset } from './avsync';
import { uuidv7 } from './util';
import { burstLive, finishLive } from './live';
import { receive, resync, serial } from './sync';
import type { DragPayload } from './dnd';
import { attrMask, mediaDuration, pristine, textClip } from './clips';
import { clipboardOf, pasteCommand, type Copied } from './copies';
import {
  cascade,
  cuts,
  insertionOf,
  lookCommands,
  mediaInsertion,
  nearestCut,
  placeCommands,
  transitionCommand,
  type Cut,
  type Insertion,
} from './insert';
import { openText, textSession } from './textSession';
import { t } from './i18n';
import { askConfirm } from '../components/Prompt';

/** Applies a command and mirrors the result; reports errors as toasts. */
export function run(cmd: Command, quiet = false): Promise<boolean> {
  void finishLive();
  return serial(async () => {
    try {
      await receive(await api().apply(cmd));
      return true;
    } catch (e) {
      const msg = String(e);
      if (!quiet && !msg.includes('nothing to do')) toast(msg.replace(/^Error: /, ''), 'error');
      return false;
    }
  });
}

/** Clips a change is about; those a ripple only moved along count if there are no others. */
function touchedBy(r: ApplyResult): string[] {
  const moved: string[] = [];
  const changed: string[] = [];
  for (const c of r.changes) {
    if (c.type !== 'clipUpsert') continue;
    const old = project.clips[c.clip.id];
    const plain = (x: Clip): string => JSON.stringify([x.kind, x.duration, x.name, x.enabled, x.transitionOut]);
    (old && plain(old) === plain(c.clip) ? moved : changed).push(c.clip.id);
  }
  return changed.length ? changed : moved;
}

/** Selects what undo or redo changed and scrolls the timeline to it if it is out of view. */
export function reveal(ids: string[]): void {
  if (!ids.length) return;
  select(ids);
  const px = (t: number): number => (t / FLICKS_PER_SECOND) * ui.pxPerSec;
  const [a, b] = [ui.scrollX, ui.scrollX + viewportWidth];
  const spans = ids
    .flatMap((id) => project.clips[id] ?? [])
    .map((c) => [px(c.start), px(c.start + c.duration)] as const);
  if (spans.some(([x0, x1]) => x1 > a && x0 < b)) return;
  setUi('scrollX', Math.max(0, Math.min(...spans.map(([x0]) => x0)) - viewportWidth / 3));
}

// Undo/redo first commit a running gesture, so they act on what is shown.
function history(kind: 'undo' | 'redo' | number): Promise<void> {
  void finishLive();
  return serial(async () => {
    try {
      const r = await (typeof kind === 'number'
        ? api().historyJump(kind)
        : kind === 'undo'
          ? api().undo()
          : api().redo());
      const ids = touchedBy(r);
      await receive(r);
      if (!textSession()) reveal(ids.filter((id) => project.clips[id]));
    } catch {
      /* nothing to undo/redo */
    }
  });
}
export const undo = (): Promise<void> => history('undo');
export const redo = (): Promise<void> => history('redo');
/** Goes to the state with this many steps in effect. */
export const historyJump = (applied: number): Promise<void> => history(applied);

async function imported(assets: MediaAsset[]): Promise<MediaAsset[]> {
  if (!assets.length) return assets;
  // The patch event may still be on its way.
  if (assets.some((a) => !project.media[a.id])) await serial(resync);
  // New files go into the folder that is open.
  const bin = ui.mediaBin;
  const loose = assets.filter((a) => !project.media[a.id]?.bin).map((a) => a.id);
  if (bin && project.bins.some((b) => b.id === bin) && loose.length)
    await run({ type: 'setMediaProps', ids: loose, patch: { bin } }, true);
  toast(
    assets.length === 1
      ? t('Imported {file}', { file: assets[0]?.name })
      : t('Imported {n} files', { n: assets.length }),
  );
  return assets;
}

const importFailed = (e: unknown): MediaAsset[] => {
  toast(String(e).replace(/^Error: /, ''), 'error');
  return [];
};

/** Imports files and guarantees the UI project store updates immediately. */
export async function importMedia(files: File[] | string[]): Promise<MediaAsset[]> {
  return files.length ? api().importFiles(files).then(imported).catch(importFailed) : [];
}

/** Opens the system file picker and imports selected media files. */
export const pickAndImportMedia = (): Promise<MediaAsset[]> => api().pickAndImport().then(imported).catch(importFailed);

export const importFolder = (): Promise<MediaAsset[]> => api().importFolder().then(imported).catch(importFailed);
export const importSequence = (): Promise<MediaAsset[]> =>
  api()
    .importSequence(fps())
    .then((a) => imported(a ? [a] : []))
    .catch(importFailed);

// ---------------------------------------------------------------- playback

/** Length of what the player shows. */
const shownDuration = (): number => {
  const a = project.media[ui.sourcePreviewId ?? ''];
  return a ? mediaDuration(a) : duration();
};
const shownFps = (): { num: number; den: number } => project.media[ui.sourcePreviewId ?? '']?.info.fps ?? fps();

/** Moves the playhead of the timeline; the player goes back to it from a source file. */
export function seek(t: number, scrub = false): void {
  if (ui.sourcePreviewId) {
    parkPlayhead(Math.min(t, duration()));
    setUi('sourcePreviewId', null);
    return;
  }
  seekMonitor(t, scrub);
}

/** Moves the playhead without leaving the source file that is shown. */
export function moveHead(t: number): void {
  if (ui.sourcePreviewId) parkPlayhead(Math.min(t, duration()));
  else seek(t);
}

/** Moves within what the player shows: the timeline or a source file. */
export function seekMonitor(t: number, scrub = false): void {
  const tt = Math.round(Math.max(0, Math.min(t, Math.max(shownDuration(), 0))));
  setPlayhead(tt);
  api().seek(tt, scrub);
}

/** Pauses exactly where the playhead is shown (no jump after the click). */
export function pause(): void {
  if (rangeLoop) stopRangeLoop();
  if (!playing()) {
    api().pause();
    return;
  }
  api().pause(freezeForPause());
}

export function togglePlay(): void {
  if (playing()) pause();
  else {
    if (monitorTime() >= shownDuration() - frameDuration(shownFps())) seekMonitor(0);
    api().play(1);
  }
}

const SHUTTLE = [-8, -4, -2, -1, 0, 1, 2, 4, 8];
let shuttleIdx = 4;
export function shuttle(dir: -1 | 0 | 1): void {
  if (dir === 0) {
    shuttleIdx = 4;
    pause();
    return;
  }
  const cur = SHUTTLE[shuttleIdx] ?? 0;
  if (Math.sign(cur) !== dir) shuttleIdx = dir > 0 ? 5 : 3;
  else shuttleIdx = Math.max(0, Math.min(SHUTTLE.length - 1, shuttleIdx + dir));
  api().play(SHUTTLE[shuttleIdx] ?? 1);
}

/** “Play range” repeats until the playback stops or the range is cleared. */
let rangeLoop = false;
function stopRangeLoop(): void {
  rangeLoop = false;
  api().setLoop(null);
}

export function playRange(): void {
  const source = project.media[ui.sourcePreviewId ?? ''];
  const a = source ? (source.marks?.start ?? 0) : (ui.inPoint ?? 0);
  const b = source ? a + (source.marks?.duration ?? shownDuration()) : (ui.outPoint ?? duration());
  if (b <= a) return;
  rangeLoop = true;
  api().setLoop({ start: a, duration: b - a });
  seekMonitor(a);
  api().play(1);
}

export function stepFrames(n: number): void {
  if (playing()) pause();
  const fd = frameDuration(shownFps());
  seekMonitor(floorToFrame(clockNow(), shownFps()) + n * fd);
}

export function editPoints(): number[] {
  const set = new Set<number>([0]);
  for (const c of Object.values(project.clips)) {
    set.add(c.start);
    set.add(c.start + c.duration);
  }
  return [...set].sort((a, b) => a - b);
}

export function jumpEdit(dir: 1 | -1): void {
  const source = project.media[ui.sourcePreviewId ?? ''];
  const t = monitorTime();
  const m = source?.marks;
  const pts = source ? [0, ...(m ? [m.start, m.start + m.duration] : []), mediaDuration(source)] : editPoints();
  const target = dir > 0 ? pts.find((p) => p > t + 1) : [...pts].reverse().find((p) => p < t - 1);
  if (target !== undefined) seekMonitor(target);
}

// ---------------------------------------------------------------- selection

export const selectedClips = (): ClipState[] =>
  ui.selection.map((id) => project.clips[id]).filter((c): c is ClipState => !!c);

const reachable = (c: ClipState): boolean => !project.tracks[c.trackId]?.locked;

export function selectAll(): void {
  select(
    Object.values(project.clips)
      .filter(reachable)
      .map((c) => c.id),
  );
}

function clipsUnderPlayhead(): ClipState[] {
  const t = playhead();
  return Object.values(project.clips).filter(
    (c) => c.start <= t && t < c.start + c.duration && !project.tracks[c.trackId]?.locked,
  );
}

export function selectSide(side: 'left' | 'right'): void {
  const t = playhead();
  const ids = Object.values(project.clips)
    .filter((c) => reachable(c) && (side === 'left' ? c.start + c.duration <= t : c.start >= t))
    .map((c) => c.id);
  select(ids);
}

export function selectUnderPlayhead(): void {
  const cur = selectedClips()[0];
  const t = playhead();
  const trackId = cur?.trackId ?? mainTrack()?.id;
  if (!trackId) return;
  const hit = clipsOf(trackId).find((c) => c.start <= t && t < c.start + c.duration);
  if (hit) select([hit.id]);
}

// ---------------------------------------------------------------- editing

const ids = (): string[] => ui.selection.filter((id) => project.clips[id]);

export async function split(all = false): Promise<void> {
  const t = Math.round(playhead());
  if (all) {
    await run({ type: 'split', time: t, scope: { type: 'allTracks' } });
    return;
  }
  const spanning = (c: ClipState): boolean =>
    c.start < t && t < c.start + c.duration && !project.tracks[c.trackId]?.locked;
  const selSpanning = selectedClips()
    .filter(spanning)
    .map((c) => c.id);
  if (selSpanning.length) {
    await run({ type: 'split', time: t, scope: { type: 'clips', ids: selSpanning } });
    return;
  }
  const main = mainTrack();
  const mainHit = main && !main.locked ? clipsOf(main.id).find(spanning) : undefined;
  if (mainHit) {
    await run({ type: 'split', time: t, scope: { type: 'clips', ids: [mainHit.id] } });
    return;
  }
  // Fall back to any unlocked clip under the playhead (e.g., audio/text/overlay tracks).
  const under = clipsUnderPlayhead()
    .filter((c) => c.start < t && t < c.start + c.duration)
    .map((c) => c.id);
  if (under.length) {
    await run({ type: 'split', time: t, scope: { type: 'clips', ids: under } });
    return;
  }
  await run({ type: 'split', time: t, scope: { type: 'main' } });
}

/** Removes one keyframe or many as one step. */
export async function deleteKeys(keys = ui.selectedKeys): Promise<void> {
  const commands = keys.map((k): Command => ({ type: 'removeKeyframe', clip: k.clip, path: k.path, keyframe: k.id }));
  const only = commands[0];
  if (!only) return;
  setUi('selectedKeys', []);
  await run(commands.length === 1 ? only : { type: 'batch', label: t('Delete keyframes'), commands });
}

/** Moves the selected keyframes by frames, as far as every one of them can go. */
export async function nudgeKeys(frames: number): Promise<void> {
  const items = ui.selectedKeys.flatMap((r) => {
    const c = project.clips[r.clip];
    const k = (getPath(c, r.path) as { keyframes?: { id: string; t: number }[] } | null)?.keyframes?.find(
      (x) => x.id === r.id,
    );
    return c && k ? [{ ...r, t: k.t, hi: c.duration - k.t }] : [];
  });
  if (!items.length) return;
  const want = frames * frameDuration(fps());
  const d = Math.round(
    Math.max(Math.max(...items.map((k) => -k.t)), Math.min(Math.min(...items.map((k) => k.hi)), want)),
  );
  if (!d) return;
  // Front runners first, so that no key lands on one that is still to move.
  items.sort((a, b) => (d > 0 ? b.t - a.t : a.t - b.t));
  await run({
    type: 'batch',
    label: t('Move keyframes'),
    commands: items.map((k): Command => ({
      type: 'moveKeyframe',
      clip: k.clip,
      path: k.path,
      keyframe: k.id,
      t: k.t + d,
    })),
  });
}

export async function deleteSelected(ripple = false): Promise<void> {
  if (ui.selectedKeys.length) return deleteKeys();
  if (ui.selectedTransition) {
    await run({ type: 'setTransition', clip: ui.selectedTransition, transition: null });
    setUi('selectedTransition', null);
    return;
  }
  const sel = ids();
  if (!sel.length) return;
  if (await run({ type: 'deleteClips', ids: sel, ripple })) select([]);
}

export async function deleteSide(side: 'left' | 'right'): Promise<void> {
  const time = Math.round(playhead());
  const cmd: Command =
    side === 'left' ? { type: 'deleteLeft', time, ids: ids() } : { type: 'deleteRight', time, ids: ids() };
  await run(cmd);
}

export async function freeze(seconds = 3): Promise<void> {
  const c = selectedClips()[0] ?? clipsUnderPlayhead().find((x) => x.kind.type === 'media');
  if (!c) return;
  await run({ type: 'freeze', clip: c.id, at: Math.round(playhead()), duration: secondsToFlicks(seconds) });
}

export async function reverse(): Promise<void> {
  if (ids().length) await run({ type: 'reverse', ids: ids() });
}

async function patchSelected(
  make: (c: ClipState) => unknown,
  label?: string,
  only: (c: ClipState) => boolean = () => true,
): Promise<void> {
  const sel = selectedClips().filter(only);
  if (!sel.length) return;
  if (sel.length === 1) {
    const c = sel[0];
    if (c) await run({ type: 'setClipProps', id: c.id, patch: make(c) });
    return;
  }
  await run({
    type: 'batch',
    label: label ?? t('Change properties'),
    commands: sel.map((c) => ({ type: 'setClipProps', id: c.id, patch: make(c) })),
  });
}

const visualOf = (c: Clip): VisualProps | null => ('visual' in c.kind ? c.kind.visual : null);
const seen = (c: ClipState): boolean => visualOf(c) !== null;

export const mirror = (): Promise<void> =>
  patchSelected((c) => ({ kind: { visual: { flipH: !visualOf(c)?.flipH } } }), t('Mirror'), seen);
export const rotate90 = (): Promise<void> =>
  patchSelected((c) => ({ kind: { visual: { rotate90: ((visualOf(c)?.rotate90 ?? 0) + 1) % 4 } } }), t('Rotate'), seen);

export async function toggleEnabled(): Promise<void> {
  const sel = selectedClips();
  if (!sel.length) return;
  await run({ type: 'setEnabled', ids: sel.map((c) => c.id), enabled: !sel.every((c) => c.enabled) });
}

export async function group(): Promise<void> {
  await run({ type: 'group', ids: ids() });
}
export async function ungroup(): Promise<void> {
  const g = project.groups.find((gr) => gr.clips.some((c) => ui.selection.includes(c)));
  if (g) await run({ type: 'ungroup', group: g.id });
}
export async function compound(): Promise<void> {
  if (ids().length) await run({ type: 'createCompound', ids: ids() });
}
export async function explode(): Promise<void> {
  const c = selectedClips().find((x) => x.kind.type === 'compound');
  if (c) await run({ type: 'explodeCompound', id: c.id });
}
export async function separateAudio(): Promise<void> {
  const c = selectedClips()[0];
  if (c) await run({ type: 'separateAudio', id: c.id });
}

/** Saves the sound of a file (default: the selected clip's) as one of its own in the media bin. */
export async function extractAudio(media?: string): Promise<void> {
  const k = selectedClips().find((c) => c.kind.type === 'media')?.kind;
  const id = media ?? (k?.type === 'media' ? k.media : undefined);
  if (!id) return;
  toast(t('Extracting audio…'));
  try {
    const a = await api().extractAudio(id);
    if (!project.media[a.id]) await serial(resync);
    toast(t('Added {name} to the media bin', { name: a.name }));
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
  }
}

// ---------------------------------------------------------------- gaps and ranges

export const closeGaps = (track: string, at: number | null = null): Promise<boolean> =>
  run({ type: 'closeGaps', track, at: at === null ? null : Math.round(at) });

/** The in/out range, open ends filled in; `null` if there is none. */
export function range(): { start: number; end: number } | null {
  if (ui.inPoint === null && ui.outPoint === null) return null;
  const start = Math.round(ui.inPoint ?? 0);
  const end = Math.round(ui.outPoint ?? duration());
  return end > start ? { start, end } : null;
}

/** Cuts the in/out range out of all unlocked tracks, closing the gap (extract) or leaving it (lift). */
export async function deleteRange(ripple: boolean): Promise<void> {
  const r = range();
  if (!r) {
    toast(t('Set an in and an out point first (I and O)'));
    return;
  }
  if (await run({ type: 'deleteRange', ...r, ripple })) {
    select([]);
    if (ripple) {
      clearRange();
      seek(r.start);
    }
  }
}

export const insertTime = (at: number, seconds: number): Promise<boolean> =>
  run({ type: 'insertTime', at: Math.round(at), duration: secondsToFlicks(seconds) });

/** Changes the speed of a clip so that it fills the in/out range. */
export async function fitToRange(): Promise<void> {
  const c = selectedClips()[0];
  const r = range();
  if (!r || c?.kind.type !== 'media') {
    toast(t('Select a clip and set an in and an out point first (I and O)'));
    return;
  }
  const rate = Math.max(0.1, Math.min(100, (meanRate(c.kind.speed) * c.duration) / (r.end - r.start)));
  await run({
    type: 'batch',
    label: t('Fit to range'),
    commands: [
      {
        type: 'setSpeed',
        id: c.id,
        speed: { type: 'constant', rate, preservePitch: c.kind.speed.preservePitch },
      },
      { type: 'moveClips', ids: [c.id], delta: r.start - c.start, track: null },
    ],
  });
}

// ---------------------------------------------------------------- labels and sync

const patchClips = async (label: string, patch: unknown): Promise<void> => {
  const commands = ids().map((id): Command => ({ type: 'setClipProps', id, patch }));
  if (commands.length) await run({ type: 'batch', label, commands });
};
export const setLabel = (color: string | null): Promise<void> => patchClips(t('Label'), { label: color });
export const renameClips = (name: string): Promise<void> => patchClips(t('Rename clip'), { name });

/** Selects every clip made from the same file (or of the same kind). */
export function selectSame(): void {
  const c = selectedClips()[0];
  if (!c) return;
  const k = c.kind;
  select(
    Object.values(project.clips)
      .filter((x) =>
        k.type === 'media' ? x.kind.type === 'media' && x.kind.media === k.media : x.kind.type === k.type,
      )
      .filter(reachable)
      .map((x) => x.id),
  );
}
export const selectLabel = (color: string): void =>
  select(
    Object.values(project.clips)
      .filter((c) => c.label === color && reachable(c))
      .map((c) => c.id),
  );
export const selectTrack = (track: string): void => select(clipsOf(track).map((c) => c.id));

/** Shows a clip's file in the media bin. */
export function revealInBin(): void {
  const k = selectedClips()[0]?.kind;
  if (k?.type === 'media')
    setUi({ leftTab: 'import', mediaBin: project.media[k.media]?.bin ?? null, mediaSelection: [k.media] });
}

/** Brings a linked clip back in step with its partner by moving it, or its source under it. */
export async function resyncClip(how: 'move' | 'slip'): Promise<void> {
  const c = selectedClips()[0];
  const off = c && syncOffset(c.id);
  if (!c || !off) return;
  await run(
    how === 'move'
      ? { type: 'moveClips', ids: [c.id], delta: -off, track: null, unlinked: true }
      : { type: 'slipClip', id: c.id, delta: off, unlinked: true },
  );
}

/** Removes tracks without clips. */
export async function deleteEmptyTracks(): Promise<void> {
  const commands = trackList()
    .filter((t) => !t.isMain && !t.clipIds.length)
    .map((t): Command => ({ type: 'removeTrack', id: t.id }));
  if (commands.length) await run({ type: 'batch', label: t('Delete empty tracks'), commands });
  else toast(t('There are no empty tracks'));
}

let nudged = 0;
/** Moves the selection by frames; quick repeats are one undo step. */
export function nudge(frames: number): void {
  const list = ids();
  if (!list.length) return;
  const { edit, fresh } = burstLive(`nudge ${list.join()}`, t('Nudge'));
  nudged = (fresh ? 0 : nudged) + frames;
  // Not past the start: coming back must not eat up presses.
  const first = Math.min(...selectedClips().map((c) => c.start));
  nudged = Math.max(nudged, -Math.floor(first / frameDuration(fps())));
  edit.update(nudged ? [{ type: 'moveClips', ids: list, delta: nudged * frameDuration(fps()), track: null }] : [], {
    layout: true,
  });
}

/** Moves the selection to the next track of its kind, or to a new one. */
export async function moveTrack(dir: -1 | 1): Promise<void> {
  const c = selectedClips()[0];
  if (!c) return;
  const kind = project.tracks[c.trackId]?.kind;
  const row = project.trackOrder.filter((id) => project.tracks[id]?.kind === kind);
  const next = row[row.indexOf(c.trackId) + dir];
  // Nothing goes below the main track but sound.
  if (!next && dir > 0 && project.tracks[c.trackId]?.isMain) return;
  const track: TrackTarget = next
    ? { type: 'existing', id: next }
    : { type: dir < 0 ? 'newAbove' : 'newBelow', id: c.trackId };
  await run({ type: 'moveClips', ids: [c.id, ...ids().filter((id) => id !== c.id)], delta: 0, track });
}

/** Louder or quieter by `db`: the whole volume curve moves. */
export async function volumeStep(db: number): Promise<void> {
  const commands = selectedClips().flatMap((c): Command[] => {
    if (c.kind.type !== 'media') return [];
    const v = c.kind.audio.volumeDb;
    const step = (x: number): number => Math.max(-60, Math.min(20, x + db));
    const volumeDb = {
      base: step(v.base),
      ...(v.keyframes?.length ? { keyframes: v.keyframes.map((k) => ({ ...k, value: step(k.value) })) } : {}),
    };
    return [{ type: 'setClipProps', id: c.id, patch: { kind: { audio: { volumeDb } } } }];
  });
  if (commands.length) await run({ type: 'batch', label: t('Volume'), commands });
}

// ---------------------------------------------------------------- clipboard

/** Keyframes as copied: times from the first one. */
interface CopiedKeys {
  path: string;
  keys: { dt: number; value: KfValue; interp: Interp | null }[];
}

function copyKeys(): boolean {
  const found = ui.selectedKeys.flatMap((r) => {
    const c = project.clips[r.clip];
    const k = (
      getPath(c, r.path) as { keyframes?: { id: string; t: number; value: KfValue; interp?: Interp }[] } | null
    )?.keyframes?.find((x) => x.id === r.id);
    return k ? [{ path: r.path, k }] : [];
  });
  if (!found.length) return false;
  const t0 = Math.min(...found.map((f) => f.k.t));
  const by = new Map<string, CopiedKeys>();
  for (const { path, k } of found) {
    const at = by.get(path) ?? { path, keys: [] };
    at.keys.push({ dt: k.t - t0, value: k.value, interp: k.interp ?? null });
    by.set(path, at);
  }
  setUi('clipboard', { kind: 'keys', json: JSON.stringify([...by.values()]) });
  toast(found.length === 1 ? t('Keyframe copied') : t('{n} keyframes copied', { n: found.length }));
  return true;
}

/** Sets copied keyframes on the selected clips from the playhead on, where they have the property. */
async function pasteKeys(data: CopiedKeys[]): Promise<void> {
  const commands = selectedClips().flatMap((c) =>
    data.flatMap(({ path, keys }) =>
      getPath(c, path) === undefined
        ? []
        : keys.flatMap((k): Command[] => {
            const t = Math.round(playhead() - c.start + k.dt);
            return t < 0 || t > c.duration
              ? []
              : [{ type: 'setKeyframe', clip: c.id, path, t, value: k.value, interp: k.interp }];
          }),
    ),
  );
  if (commands.length) await run({ type: 'batch', label: t('Paste keyframes'), commands });
  else toast(t('Select a clip under the playhead that has these properties'));
}

export function copy(): void {
  if (ui.selectedKeys.length && copyKeys()) return;
  const data = clipboardOf(selectedClips());
  if (data) setUi('clipboard', { kind: 'clips', json: JSON.stringify(data) });
}

export async function cut(): Promise<void> {
  copy();
  await deleteSelected(false);
}

async function insertCopies(data: Copied, at: number, label: string): Promise<void> {
  const p = pasteCommand(data, at, ui.placeMode);
  if (await run({ type: 'batch', label, commands: [p.command] })) select(p.ids);
}

export async function paste(): Promise<void> {
  const cb = ui.clipboard;
  if (cb?.kind === 'keys') return pasteKeys(JSON.parse(cb.json) as CopiedKeys[]);
  if (cb?.kind !== 'clips') return;
  await insertCopies(JSON.parse(cb.json) as Copied, Math.max(0, Math.round(playhead())), t('Paste'));
}

/** Copies the selection right after itself; the playhead and clipboard stay as they are. */
export async function duplicate(times = 1): Promise<void> {
  const data = clipboardOf(selectedClips());
  if (!data) return;
  const end = Math.max(...data.clips.map((c) => c.start + c.duration));
  const span = end - Math.min(...data.clips.map((c) => c.start));
  const copies = Array.from({ length: times }, (_, i) => pasteCommand(data, end + i * span, 'auto'));
  if (await run({ type: 'batch', label: t('Duplicate'), commands: copies.map((c) => c.command) }))
    select(copies.flatMap((c) => c.ids));
}

export function copyAttributes(): void {
  const c = selectedClips()[0];
  if (c) {
    setUi('clipboard', { kind: 'attributes', json: JSON.stringify(c) });
    toast(t('Attributes copied'));
  }
}

export async function pasteAttributes(mask?: AttrMask): Promise<void> {
  const cb = ui.clipboard;
  if (!cb || cb.kind !== 'attributes' || !ids().length) return;
  const source = JSON.parse(cb.json) as Clip;
  await run({ type: 'pasteAttributes', ids: ids(), source, mask: mask ?? attrMask(true) });
}

/** Puts the chosen attributes of the selected clips back to what new clips have. */
export async function removeAttributes(mask: AttrMask): Promise<void> {
  const commands = selectedClips().map((c): Command => ({
    type: 'pasteAttributes',
    ids: [c.id],
    source: pristine(c),
    mask,
  }));
  if (commands.length) await run({ type: 'batch', label: t('Remove attributes'), commands });
}

// ---------------------------------------------------------------- inserts

/** Where new clips go: at the playhead unless told otherwise. */
interface InsertAt {
  at?: number;
  target?: TrackTarget;
  mode?: PlaceMode;
}

/** Places new clips as one step and selects them. */
export async function insertClips(ins: Insertion, o: InsertAt = {}): Promise<string[]> {
  const at = Math.max(0, Math.round(o.at ?? playhead()));
  const commands = placeCommands(ins, at, o.target ?? { type: 'auto' }, o.mode ?? ui.placeMode);
  const only = commands[0];
  if (!only) return [];
  if (!(await run(commands.length === 1 ? only : { type: 'batch', label: ins.label, commands }))) return [];
  const made = ins.clips.map((c) => c.clip.id).filter((id) => project.clips[id]);
  select(made);
  return made;
}

/** Adds one new clip at the playhead, beside others that sit in the same spot. */
async function insertOne(p: DragPayload, o: InsertAt = {}): Promise<string | undefined> {
  const ins = insertionOf(p);
  if (!ins) return undefined;
  const at = o.at ?? playhead();
  return (await insertClips({ ...ins, clips: ins.clips.map((c) => ({ ...c, clip: cascade(c.clip, at) })) }, o))[0];
}

/** Adds a text and starts typing in it; its placeholder is selected. */
export async function addText(content = t('Default text'), kind?: ClipKind): Promise<void> {
  const clip = cascade(textClip(content, kind), playhead());
  const [id] = await insertClips({ label: t('Add text'), clips: [{ at: 0, clip }], group: false });
  if (id) openText(id, { canvas: true, at: 'all', created: true });
}

export async function addTextPreset(presetId: string): Promise<void> {
  const id = await insertOne({ kind: 'text', id: presetId });
  if (id) openText(id, { canvas: true, at: 'all', created: true });
}

/** Puts all layers of a template at the playhead, grouped, as one step. */
export async function addTextTemplate(id: string): Promise<void> {
  const ins = insertionOf({ kind: 'template', id });
  if (ins) await insertClips(ins);
}

const mainFor = (assets: MediaAsset[]): TrackTarget => ({
  type: assets.some((a) => a.kind !== 'audio') ? 'main' : 'auto',
});

/** "+" on a media card: add at the playhead on the main track (or audio track). */
export async function addMedia(
  a: MediaAsset | MediaAsset[],
  target?: TrackTarget,
  at = playhead(),
  part?: TimeRange,
): Promise<void> {
  const list = Array.isArray(a) ? a : [a];
  const ins = mediaInsertion(list, part ? { part } : {});
  if (ins) await insertClips(ins, { at, target: target ?? mainFor(list) });
}

/** Adds the selected media-bin assets to the timeline back to back at the playhead. */
export function addMediaSelection(): Promise<void> {
  return addMedia(ui.mediaSelection.flatMap((id) => project.media[id] ?? []));
}

/** Whether a clip shows one of the files, also inside a compound clip. */
function usesMedia(k: ClipKind, media: ReadonlySet<string>): boolean {
  const used = new Set<string>();
  collectMedia(k, used);
  return [...used].some((id) => media.has(id));
}

/**
 * Removes media-bin assets. Media used on the timeline takes its clips with
 * it, so that case asks first (one undo step either way).
 */
export async function removeMedia(idsToRemove: string[]): Promise<void> {
  const list = idsToRemove.filter((id) => project.media[id]);
  if (!list.length) return;
  const gone = new Set(list);
  const n = Object.values(project.clips).filter((c) => usesMedia(c.kind, gone)).length;
  const elsewhere = list.some((id) => project.usedOutside.includes(id));
  if (n || elsewhere) {
    const what =
      list.length === 1 ? `"${project.media[list[0] ?? '']?.name ?? ''}"` : t('these {n} files', { n: list.length });
    const ok = await askConfirm(
      t('Remove media'),
      elsewhere
        ? t('The main timeline uses {what}. Removing also deletes its clips there.', { what })
        : t('{n} clips use {what}. Removing also deletes them from the timeline.', { n, what }),
      { ok: t('Remove'), danger: true },
    );
    if (!ok) return;
  }
  if (list.includes(ui.sourcePreviewId ?? '')) setUi('sourcePreviewId', null);
  if (await run({ type: 'removeMedia', ids: list }))
    setUi(
      'mediaSelection',
      ui.mediaSelection.filter((id) => !list.includes(id)),
    );
}

/** Imports a bundled sound effect (`assets/sfx/<file>`) and adds it to the timeline. */
export async function addSfx(file: string, target: TrackTarget = { type: 'auto' }, at = playhead()): Promise<void> {
  if (api().kind === 'mock') {
    toast(t('Sound effects are loaded from the app bundle in the desktop build'));
    return;
  }
  const [a] = await importMedia([`asset://${file}`]);
  if (a) await addMedia(a, target, at);
}

const addAt =
  (kind: DragPayload['kind']) =>
  async (id: string, at = playhead()): Promise<void> => {
    await insertOne({ kind, id }, { at });
  };
export const addEffectClip = addAt('effect');
export const addFilterClip = addAt('filter');
export const addSticker = addAt('sticker');
export const addShape = addAt('shape');
export const addAdjustmentClip = (at = playhead()): Promise<void> => addAt('adjustment')('', at);

/** The cut after the selected clip, or the one nearest the playhead on the main track. */
export function cutFor(): Cut | null {
  const picked = project.clips[ui.selectedTransition ?? ''];
  if (picked) return cuts(picked.trackId).find((c) => c.left.id === picked.id) ?? null;
  const sel = selectedClips()[0];
  return (
    (sel && cuts(sel.trackId).find((c) => c.left.id === sel.id)) ??
    nearestCut(sel ? sel.start + sel.duration : playhead(), sel?.trackId)
  );
}

/** The cuts between selected clips. */
function cutsWithin(): Cut[] {
  const picked = new Set(ui.selection);
  if (picked.size < 2) return [];
  const end = (c: ClipState): number => c.start + c.duration;
  return cuts().filter(
    (cut) =>
      picked.has(cut.left.id) &&
      clipsOf(cut.track).some((n) => picked.has(n.id) && Math.abs(n.start - end(cut.left)) < frameDuration(fps()) / 2),
  );
}

/** Adds a transition at that cut, or at every cut between the selected clips. */
export async function addTransition(kindId: string): Promise<void> {
  const chosen = cutsWithin();
  if (chosen.length > 1) {
    await run({
      type: 'batch',
      label: t('Add transitions'),
      commands: chosen.map((c) => transitionCommand(kindId, c)),
    });
    return;
  }
  const cut = chosen[0] ?? cutFor();
  if (!cut) {
    toast(t('Transitions go between two clips that touch: add a second clip first'));
    return;
  }
  if (await run(transitionCommand(kindId, cut))) {
    setUi({ selection: [], selectedTransition: cut.left.id, inspectorTab: 'transition' });
  }
}

/** Adds an effect or filter to the selected clips, or as a clip of its own. */
async function applyLook(p: DragPayload): Promise<void> {
  const commands = lookCommands(p, selectedClips());
  const only = commands[0];
  if (only)
    await run(commands.length === 1 ? only : { type: 'batch', label: t('Add {kind}', { kind: t(p.kind) }), commands });
  else await insertOne(p);
}
export const applyEffect = (id: string): Promise<void> => applyLook({ kind: 'effect', id });
export const applyFilter = (id: string): Promise<void> => applyLook({ kind: 'filter', id });
export const applyPreset = (id: string): Promise<void> => applyLook({ kind: 'preset', id });

// ---------------------------------------------------------------- markers & toggles

/** Adds a marker (at the playhead) and returns its id. */
export async function addMarker(at = playhead()): Promise<string | null> {
  const id = uuidv7();
  const ok = await run({
    type: 'addMarker',
    marker: { id, time: Math.round(Math.max(0, at)), color: '#22d3d8', label: '' },
  });
  return ok ? id : null;
}

/** Markers that move with their clips: one on every selected clip under `at`. */
export async function addClipMarker(at = playhead()): Promise<void> {
  const commands = selectedClips()
    .filter((c) => c.start <= at && at < c.start + c.duration)
    .map((c): Command => ({
      type: 'setClipProps',
      id: c.id,
      patch: {
        markers: [...(c.markers ?? []), { id: uuidv7(), time: Math.round(at - c.start), color: '#f2c744', label: '' }],
      },
    }));
  if (commands.length) await run({ type: 'batch', label: t('Add clip marker'), commands });
  else toast(t('Select a clip under the playhead first'));
}

/** Removes the clip markers nearest to `at`, or all of them. */
export async function removeClipMarkers(at?: number): Promise<void> {
  const commands = selectedClips()
    .filter((c) => c.markers?.length)
    .map((c): Command => {
      const list = c.markers ?? [];
      const near =
        at === undefined
          ? null
          : list.reduce((a, b) => {
              const d = (m: { time: number }): number => Math.abs(c.start + m.time - at);
              return d(b) < d(a) ? b : a;
            });
      return { type: 'setClipProps', id: c.id, patch: { markers: near ? list.filter((m) => m !== near) : [] } };
    });
  if (commands.length) await run({ type: 'batch', label: t('Delete clip markers'), commands });
}

/** The beats of the selected sound, else of all sounds, on the timeline. */
export function beatTimes(): number[] {
  const beats = (list: ClipState[]): number[] =>
    list.flatMap((c) =>
      c.kind.type === 'media'
        ? c.kind.audio.beats.filter((b) => b >= 0 && b <= c.duration).map((b) => Math.round(c.start + b))
        : [],
    );
  const own = beats(selectedClips());
  return [...new Set(own.length ? own : beats(Object.values(project.clips)))].sort((a, b) => a - b);
}

/** Splits the selected pictures (else the main track) at every `n`-th beat. */
export async function cutToBeats(n: number): Promise<void> {
  const times = beatTimes().filter((_, i) => i % n === 0);
  if (!times.length) {
    toast(t('There are no beats yet: select a sound and detect them in the Audio tab first'));
    return;
  }
  const main = mainTrack();
  const picked = selectedClips().filter((c) => project.tracks[c.trackId]?.kind !== 'audio');
  const clips = (picked.length ? picked : main ? clipsOf(main.id) : []).filter(
    (c) => !project.tracks[c.trackId]?.locked,
  );
  const frame = frameDuration(fps());
  // From the back: the first part of a split clip keeps its id.
  const commands = [...times].reverse().flatMap((time): Command[] => {
    const ids = clips.filter((c) => time - c.start >= frame && c.start + c.duration - time >= frame).map((c) => c.id);
    return ids.length ? [{ type: 'split', time, scope: { type: 'clips', ids } }] : [];
  });
  if (!commands.length) {
    toast(t('No beat falls inside these clips'));
    return;
  }
  if (await run({ type: 'batch', label: t('Cut to beats'), commands }))
    toast(t('Cut at {n} beats', { n: commands.length }));
}

export function jumpMarker(dir: 1 | -1): void {
  const t = playhead();
  const ms = [...project.markers].sort((a, b) => a.time - b.time);
  const m = dir > 0 ? ms.find((x) => x.time > t + 1) : [...ms].reverse().find((x) => x.time < t - 1);
  if (m) seek(m.time);
}

export async function toggleFlag(flag: 'magnet' | 'linkage'): Promise<void> {
  const s = project.settings;
  if (!s) return;
  await run({ type: 'setEditFlags', flags: { ...s.edit, [flag]: !s.edit[flag] } });
}

export function setIn(): void {
  setUi('inPoint', playhead());
}
export function setOut(): void {
  setUi('outPoint', playhead());
}
export function clearRange(): void {
  setUi({ inPoint: null, outPoint: null });
  api().setLoop(null);
}

const MIN_ZOOM = 2;
const MAX_ZOOM = 4000;
let viewportWidth = 1000;
/** Width of the clip area, without the track headers. */
export function setTimelineViewportWidth(w: number): void {
  viewportWidth = w;
}

/** Sets the zoom; the time at `anchorX` (default: the playhead if visible, else the middle) stays put. */
export function zoomTo(pxPerSec: number, anchorX?: number): void {
  const next = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, pxPerSec));
  const px = (playhead() / FLICKS_PER_SECOND) * ui.pxPerSec - ui.scrollX;
  const ax = anchorX ?? (px >= 0 && px <= viewportWidth ? px : viewportWidth / 2);
  const t = (ui.scrollX + ax) / ui.pxPerSec;
  setUi({ pxPerSec: next, scrollX: Math.max(0, t * next - ax) });
}

export const zoom = (factor: number, anchorX?: number): void => zoomTo(ui.pxPerSec * factor, anchorX);

/** Zoom as a slider position, 0 to 1. */
export const zoomPosition = (): number => Math.log(ui.pxPerSec / MIN_ZOOM) / Math.log(MAX_ZOOM / MIN_ZOOM);
export const setZoomPosition = (v: number): void => zoomTo(MIN_ZOOM * (MAX_ZOOM / MIN_ZOOM) ** v);

/** Shows `from`..`to` with a little room around it. */
function zoomSpan(from: number, to: number): void {
  const secs = Math.max(0.2, (to - from) / FLICKS_PER_SECOND);
  const pxPerSec = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, (viewportWidth - 80) / secs));
  const x = (from / FLICKS_PER_SECOND) * pxPerSec;
  setUi({ pxPerSec, scrollX: Math.max(0, x - 40) });
}
export function zoomFit(): void {
  zoomSpan(0, Math.max(5 * FLICKS_PER_SECOND, duration()));
  setUi('scrollX', 0);
}
export function zoomSelection(): void {
  const sel = selectedClips();
  if (!sel.length) return zoomFit();
  zoomSpan(Math.min(...sel.map((c) => c.start)), Math.max(...sel.map((c) => c.start + c.duration)));
}

export function allTracks(): ReturnType<typeof trackList> {
  return trackList();
}

// ---------------------------------------------------------------- multicam

/** Multicam segment at time `t` (the selected one first, then the topmost). */
export function multicamSegmentAt(t: number): ClipState | undefined {
  const hit = (c: ClipState | undefined): boolean =>
    !!c && c.kind.type === 'media' && !!c.kind.multicam && c.start <= t && t < c.start + c.duration;
  const sel = ui.selection.map((id) => project.clips[id]).find(hit);
  if (sel) return sel;
  for (const tid of project.trackOrder) {
    const tr = project.tracks[tid];
    if (!tr || tr.hidden || tr.kind !== 'video') continue;
    const c = tr.clipIds.map((id) => project.clips[id]).find(hit);
    if (c) return c;
  }
  return undefined;
}

/** Multicam group of the segment at time `t`, with the active angle index. */
export function multicamAt(t: number): { group: MulticamGroup; angle: number; clip: ClipState } | undefined {
  const seg = multicamSegmentAt(t);
  const k = seg?.kind;
  if (!seg || k?.type !== 'media' || !k.multicam) return undefined;
  const ref = k.multicam;
  const group = project.multicam.find((g) => g.id === ref.group);
  return group ? { group, angle: ref.angle, clip: seg } : undefined;
}

/** Builds a multicam clip from the selected clips (or selected bin media). */
export async function createMulticam(sync: 'audio' | 'timeline' | 'start'): Promise<void> {
  const clips = ui.selection.filter((id) => project.clips[id]?.kind.type === 'media');
  const media = clips.length ? [] : [...ui.mediaSelection];
  await serial(async () => {
    try {
      const r = await api().createMulticam({ clips, media, sync });
      await receive(r);
      toast(t('Multicam clip created. Press 1–9 to switch angles.'));
    } catch (e) {
      toast(String(e).replace(/^Error: /, ''), 'error');
    }
  });
}

/** Cuts to angle `angle` (0-based) at the playhead. */
export async function switchAngle(angle: number): Promise<void> {
  const t = playhead();
  const seg = multicamSegmentAt(t);
  if (!seg) return;
  await run({ type: 'switchAngle', clip: seg.id, angle, at: t });
}

/** Shows/hides the multicam angle viewer in the Player. */
export function toggleMulticamView(on = !ui.multicamView): void {
  setUi('multicamView', on);
  api().setMulticamView(on);
}

// ---------------------------------------------------------------- analysis edits

function selectedMediaClip(): ClipState | undefined {
  return ui.selection.map((id) => project.clips[id]).find((c) => c?.kind.type === 'media');
}

async function smartEdit(
  label: string,
  f: (clipId: string) => Promise<SmartEdit>,
  done: (n: number) => string,
): Promise<void> {
  const c = selectedMediaClip();
  if (!c) {
    toast(t('Select a video or audio clip first'), 'error');
    return;
  }
  await serial(async () => {
    try {
      const busy = `${label}…`;
      toast(busy);
      const r = await f(c.id);
      if (r.result) await receive(r.result);
      toast(done(r.amount));
    } catch (e) {
      toast(String(e).replace(/^Error: /, ''), 'error');
    }
  });
}

/** Writes a track's ducking as volume keyframes on its clips. */
export async function duckToKeyframes(track: string): Promise<void> {
  await finishLive();
  await serial(async () => {
    try {
      const r = await api().duckToKeyframes(track);
      if (r.result) await receive(r.result);
      toast(r.amount ? t('Volume keyframes on {n} clips', { n: r.amount }) : t('Nothing to turn down'));
    } catch (e) {
      toast(String(e).replace(/^Error: /, ''), 'error');
    }
  });
}

/** Splits the selected clip at every shot change. */
export function splitAtScenes(sensitivity = 0.5): Promise<void> {
  return smartEdit(
    t('Detecting scene changes'),
    (id) => api().splitAtScenes(id, sensitivity),
    (n) => (n ? t('Split at {n} scene changes', { n }) : t('No scene changes found')),
  );
}

/** Removes silent stretches from the selected clip (ripple). */
export function removeSilences(noiseDb = -38, minSecs = 0.6, padding = 0.15): Promise<void> {
  return smartEdit(
    t('Detecting silences'),
    (id) => api().removeSilences(id, noiseDb, minSecs, padding),
    (s) => (s > 0 ? t('Removed {s} s of silence', { s: s.toFixed(1) }) : t('No silences found')),
  );
}
