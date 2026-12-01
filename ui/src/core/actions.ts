// Editing actions shared by shortcuts, menus, toolbars and context menus.
import { api } from './ipc';
import type { AttrMask, Clip, ClipKind, Command, MediaAsset, MulticamGroup, TrackTarget } from './ipc/model';
import type { SmartEdit } from './ipc/backend';
import {
  applyResult,
  clipsOf,
  duration,
  fps,
  loadSnapshot,
  mainTrack,
  project,
  trackList,
  type ClipState,
} from './store/project';
import { select, setUi, toast, ui } from './store/ui';
import { clockNow, freezeForPause, playhead, playing, setPlayhead } from './store/playback';
import { FLICKS_PER_SECOND, floorToFrame, frameDuration, secondsToFlicks } from './time';
import { setCommandGate, uuidv7 } from './util';
import { catalog } from './catalog';
import { askConfirm } from '../components/Prompt';

// All model mutations go through one FIFO so that the backend sees them in the
// order the user produced them: a gesture's final throttled update is always
// applied before its `commitTransaction`, and undo never overtakes an edit.
let chain: Promise<unknown> = Promise.resolve();
let queued = 0;
let idle: Promise<void> | null = null;
let resolveIdle: (() => void) | null = null;
function serial<T>(f: () => Promise<T>): Promise<T> {
  queued++;
  const p = chain.then(f, f);
  chain = p
    .catch(() => undefined)
    .finally(() => {
      if (--queued === 0 && resolveIdle) {
        const r = resolveIdle;
        resolveIdle = null;
        idle = null;
        r();
      }
    });
  return p;
}
// Live (throttled) edits wait for the queue to drain, so only the newest
// value of a drag is ever sent: the preview tracks the pointer with at most
// one round trip of latency instead of an ever-growing backlog.
setCommandGate(() => {
  if (queued === 0) return null;
  idle ??= new Promise<void>((r) => (resolveIdle = r));
  return idle;
});

/** Waits until every queued command has been applied (tests, export). */
export function settled(): Promise<void> {
  return serial(() => Promise.resolve());
}

/** Applies a command and mirrors the result; reports errors as toasts. */
export function run(cmd: Command, quiet = false): Promise<boolean> {
  return serial(async () => {
    try {
      const r = await api().apply(cmd);
      if (!applyResult(r)) loadSnapshot(await api().snapshot(), r.rev);
      pruneSelection();
      return true;
    } catch (e) {
      const msg = String(e);
      if (!quiet && !msg.includes('nothing to do')) toast(msg.replace(/^Error: /, ''), 'error');
      return false;
    }
  });
}

function history(kind: 'undo' | 'redo'): Promise<void> {
  return serial(async () => {
    try {
      const r = kind === 'undo' ? await api().undo() : await api().redo();
      if (!applyResult(r)) loadSnapshot(await api().snapshot(), r.rev);
      pruneSelection();
    } catch {
      /* nothing to undo/redo */
    }
  });
}
// Undo/redo first close any gesture transaction left open, so they never act
// inside (or get swallowed by) an unfinished gesture.
export const undo = (): Promise<void> => commitTxn().then(() => history('undo'));
export const redo = (): Promise<void> => commitTxn().then(() => history('redo'));

// ---------------------------------------------------------------- transactions

let txnOpen = false;
/** Opens a transaction (one undo step for a whole gesture). Nested calls are ignored. */
export function beginTxn(label: string): Promise<void> {
  if (txnOpen) return Promise.resolve();
  txnOpen = true;
  return serial(() => api().beginTransaction(label));
}
/** True while a gesture transaction is open (tests / diagnostics). */
export const txnIsOpen = (): boolean => txnOpen;

// A gesture can never outlive window focus: if the window is deactivated
// mid-drag (or a focused editor vanished without a blur), close it so later
// edits are separate undo steps and autosave is not blocked.
if (typeof window !== 'undefined') window.addEventListener('blur', () => void commitTxn());

export function commitTxn(): Promise<void> {
  if (!txnOpen) return Promise.resolve();
  txnOpen = false;
  return serial(async () => {
    const r = await api().commitTransaction();
    if (!applyResult(r)) loadSnapshot(await api().snapshot(), r.rev);
  });
}
/** Abandons the open transaction, restoring the model exactly (Esc during a drag). */
export function rollbackTxn(): Promise<void> {
  if (!txnOpen) return Promise.resolve();
  txnOpen = false;
  return serial(async () => {
    const r = await api().rollbackTransaction();
    if (!applyResult(r)) loadSnapshot(await api().snapshot(), r.rev);
  });
}

/** Applies a backend-pushed patch (imports, proxies, relink, recordings). */
export function applyExternalPatch(r: Parameters<typeof applyResult>[0]): void {
  if (!applyResult(r)) {
    void serial(async () => {
      try {
        loadSnapshot(await api().snapshot(), r.rev);
        pruneSelection();
      } catch {
        /* project may have closed */
      }
    });
  } else pruneSelection();
}

/**
 * Drops references to entities that no longer exist (deleted clips/media,
 * removed transitions/keyframes), so no panel, gizmo or overlay keeps
 * showing a stale "ghost" of something that was deleted.
 */
export function pruneSelection(): void {
  const valid = ui.selection.filter((id) => project.clips[id]);
  if (valid.length !== ui.selection.length) select(valid);
  const tr = ui.selectedTransition;
  if (tr && !project.clips[tr]?.transitionOut) setUi('selectedTransition', null);
  const kf = ui.selectedKeyframe;
  if (kf && !project.clips[kf.clip]) setUi('selectedKeyframe', null);
  const media = ui.mediaSelection.filter((id) => project.media[id]);
  if (media.length !== ui.mediaSelection.length) setUi('mediaSelection', media);
  if (ui.sourcePreviewId && !project.media[ui.sourcePreviewId]) setUi('sourcePreviewId', null);
}

/** Imports files and guarantees the UI project store updates immediately. */
export async function importMedia(files: File[] | string[]): Promise<MediaAsset[]> {
  if (!files.length) return [];
  try {
    const assets = await api().importFiles(files);
    if (assets.length) {
      // Ensure mirror has every newly imported asset even if the event races.
      if (assets.some((a) => !project.media[a.id])) {
        const snap = await api().snapshot();
        loadSnapshot(snap, project.rev + 1);
      }
      toast(assets.length === 1 ? `Imported ${assets[0]?.name ?? 'file'}` : `Imported ${assets.length} files`);
    }
    return assets;
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
    return [];
  }
}

/** Opens the system file picker and imports selected media files. */
export async function pickAndImportMedia(): Promise<MediaAsset[]> {
  try {
    const assets = await api().pickAndImport();
    if (assets.length) {
      if (assets.some((a) => !project.media[a.id])) {
        const snap = await api().snapshot();
        loadSnapshot(snap, project.rev + 1);
      }
      toast(assets.length === 1 ? `Imported ${assets[0]?.name ?? 'file'}` : `Imported ${assets.length} files`);
    }
    return assets;
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
    return [];
  }
}

// ---------------------------------------------------------------- playback

export function seek(t: number, scrub = false): void {
  const tt = Math.round(Math.max(0, Math.min(t, Math.max(duration(), 0))));
  setPlayhead(tt);
  api().seek(tt, scrub);
}

/** Pauses exactly where the playhead is shown (no jump after the click). */
export function pause(): void {
  if (!playing()) {
    api().pause();
    return;
  }
  api().pause(freezeForPause());
}

export function togglePlay(): void {
  if (playing()) pause();
  else {
    if (playhead() >= duration() - frameDuration(fps())) seek(0);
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

export function playRange(): void {
  const a = ui.inPoint ?? 0;
  const b = ui.outPoint ?? duration();
  if (b <= a) return;
  api().setLoop({ start: a, duration: b - a });
  seek(a);
  api().play(1);
}

export function stepFrames(n: number): void {
  if (playing()) pause();
  const fd = frameDuration(fps());
  seek(floorToFrame(clockNow(), fps()) + n * fd);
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
  const t = playhead();
  const pts = editPoints();
  const target = dir > 0 ? pts.find((p) => p > t + 1) : [...pts].reverse().find((p) => p < t - 1);
  if (target !== undefined) seek(target);
}

// ---------------------------------------------------------------- selection

export const selectedClips = (): ClipState[] =>
  ui.selection.map((id) => project.clips[id]).filter((c): c is ClipState => !!c);

export function selectAll(): void {
  select(Object.keys(project.clips));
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
    .filter((c) => (side === 'left' ? c.start + c.duration <= t : c.start >= t))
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

export async function deleteSelected(ripple = false): Promise<void> {
  if (ui.selectedKeyframe) {
    const k = ui.selectedKeyframe;
    await run({ type: 'removeKeyframe', clip: k.clip, path: k.path, keyframe: k.id });
    setUi('selectedKeyframe', null);
    return;
  }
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

export async function freeze(): Promise<void> {
  const c = selectedClips()[0] ?? clipsUnderPlayhead().find((x) => x.kind.type === 'media');
  if (!c) return;
  await run({ type: 'freeze', clip: c.id, at: Math.round(playhead()), duration: secondsToFlicks(3) });
}

export async function reverse(): Promise<void> {
  if (ids().length) await run({ type: 'reverse', ids: ids() });
}

async function patchSelected(make: (c: ClipState) => unknown, label?: string): Promise<void> {
  const sel = selectedClips();
  if (!sel.length) return;
  if (sel.length === 1) {
    const c = sel[0];
    if (c) await run({ type: 'setClipProps', id: c.id, patch: make(c) });
    return;
  }
  await run({
    type: 'batch',
    label: label ?? 'Change properties',
    commands: sel.map((c) => ({ type: 'setClipProps', id: c.id, patch: make(c) })),
  });
}

function visualOf(c: Clip): { flipH: boolean; flipV: boolean; rotate90: number } | null {
  const k = c.kind;
  if (k.type === 'media' || k.type === 'text' || k.type === 'sticker' || k.type === 'compound' || k.type === 'caption')
    return k.visual;
  return null;
}

export const mirror = (): Promise<void> =>
  patchSelected((c) => ({ kind: { visual: { flipH: !visualOf(c)?.flipH } } }), 'Mirror');
export const rotate90 = (): Promise<void> =>
  patchSelected((c) => ({ kind: { visual: { rotate90: ((visualOf(c)?.rotate90 ?? 0) + 1) % 4 } } }), 'Rotate');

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

export async function nudge(frames: number): Promise<void> {
  if (!ids().length) return;
  await run({ type: 'moveClips', ids: ids(), delta: frames * frameDuration(fps()), track: null });
}

export async function moveTrack(dir: -1 | 1): Promise<void> {
  const c = selectedClips()[0];
  if (!c) return;
  const order = project.trackOrder;
  const idx = order.indexOf(c.trackId);
  const target = order[idx + dir];
  const track: TrackTarget = target
    ? { type: 'existing', id: target }
    : dir < 0
      ? { type: 'newAbove', id: c.trackId }
      : { type: 'newBelow', id: c.trackId };
  await run({ type: 'moveClips', ids: [c.id], delta: 0, track });
}

export async function volumeStep(db: number): Promise<void> {
  await patchSelected((c) => {
    const a = c.kind.type === 'media' ? c.kind.audio.volumeDb.base : 0;
    return { kind: { audio: { volumeDb: { base: Math.max(-60, Math.min(20, a + db)) } } } };
  }, 'Volume');
}

// ---------------------------------------------------------------- clipboard

export function copy(): void {
  const sel = selectedClips();
  if (!sel.length) return;
  setUi('clipboard', { kind: 'clips', json: JSON.stringify(sel) });
}

export async function cut(): Promise<void> {
  copy();
  await deleteSelected(false);
}

export async function paste(): Promise<void> {
  const cb = ui.clipboard;
  if (!cb || cb.kind !== 'clips') return;
  const clips = JSON.parse(cb.json) as ClipState[];
  if (!clips.length) return;
  const t0 = Math.min(...clips.map((c) => c.start));
  const at = playhead();
  // Group by source track to keep relative layout.
  const byTrack = new Map<string, ClipState[]>();
  for (const c of clips) byTrack.set(c.trackId, [...(byTrack.get(c.trackId) ?? []), c]);
  const commands: Command[] = [];
  for (const [, list] of byTrack) {
    list.sort((a, b) => a.start - b.start);
    for (const c of list) {
      const fresh: Clip = {
        id: uuidv7(),
        name: c.name,
        start: 0,
        duration: c.duration,
        enabled: c.enabled,
        kind: c.kind,
        attachedTo: null,
        link: null,
        transitionOut: null,
      };
      commands.push({
        type: 'insertClips',
        at: Math.round(Math.max(0, at + (c.start - t0))),
        track: { type: 'auto' },
        clips: [fresh],
      });
    }
  }
  await run({ type: 'batch', label: 'Paste', commands });
}

export async function duplicate(): Promise<void> {
  copy();
  const sel = selectedClips();
  if (!sel.length) return;
  const end = Math.max(...sel.map((c) => c.start + c.duration));
  setPlayhead(end);
  await paste();
}

export function copyAttributes(): void {
  const c = selectedClips()[0];
  if (c) {
    setUi('clipboard', { kind: 'attributes', json: JSON.stringify(c) });
    toast('Attributes copied');
  }
}

export async function pasteAttributes(mask?: AttrMask): Promise<void> {
  const cb = ui.clipboard;
  if (!cb || cb.kind !== 'attributes' || !ids().length) return;
  const source = JSON.parse(cb.json) as Clip;
  const m: AttrMask = mask ?? {
    transform: true,
    blend: true,
    mask: true,
    adjustment: true,
    filter: true,
    effects: true,
    animation: true,
    speed: true,
    audio: true,
  };
  await run({ type: 'pasteAttributes', ids: ids(), source, mask: m });
}

// ---------------------------------------------------------------- inserts

export const defaultTextKind = (content: string): ClipKind => {
  const preset = catalog.textPresets[0];
  return {
    type: 'text',
    content,
    style: preset ? { ...preset.style, presetId: null } : (undefined as never),
    visual: {
      position: { base: { x: 0, y: 0 } },
      scale: { base: { x: 1, y: 1 } },
      uniformScale: true,
      rotation: { base: 0 },
      opacity: { base: 1 },
      blendMode: 'normal',
      crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
      flipH: false,
      flipV: false,
      rotate90: 0,
    },
    animation: { in: null, out: null, combo: null, loop: null },
    bubble: null,
    effects: [],
  };
};

export async function addText(content = 'Default text', kind?: ClipKind): Promise<void> {
  const clip: Clip = {
    id: uuidv7(),
    name: content.slice(0, 32),
    start: 0,
    duration: secondsToFlicks(3),
    enabled: true,
    kind: kind ?? defaultTextKind(content),
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
  if (
    await run({ type: 'insertClips', at: Math.round(Math.max(0, playhead())), track: { type: 'auto' }, clips: [clip] })
  )
    select([clip.id]);
}

export function newMediaClip(a: MediaAsset): Clip {
  const dur =
    a.kind === 'image' || (a.kind === 'animatedImage' && a.info.duration <= 0) ? secondsToFlicks(5) : a.info.duration;
  return {
    id: uuidv7(),
    name: a.name,
    start: 0,
    duration: Math.max(dur, frameDuration(fps())),
    enabled: true,
    kind: {
      type: 'media',
      media: a.id,
      sourceIn: 0,
      speed: { type: 'constant', rate: 1, preservePitch: true },
      reversed: false,
      freeze: null,
      visual: {
        position: { base: { x: 0, y: 0 } },
        scale: { base: { x: 1, y: 1 } },
        uniformScale: true,
        rotation: { base: 0 },
        opacity: { base: 1 },
        blendMode: 'normal',
        crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
        flipH: false,
        flipV: false,
        rotate90: 0,
      },
      audio: {
        volumeDb: { base: 0 },
        pan: { base: 0 },
        fadeIn: 0,
        fadeOut: 0,
        normalize: null,
        measuredLufs: null,
        voiceFx: null,
        beats: [],
        muted: false,
      },
      effects: [],
      filter: null,
      adjustment: emptyAdjust(),
      mask: null,
      chromaKey: null,
      animation: { in: null, out: null, combo: null, loop: null },
      frameBlend: false,
      audioOnly: false,
    },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
}

export function emptyAdjust(): Extract<ClipKind, { type: 'media' }>['adjustment'] {
  const z = { base: 0 };
  const hsl = { hue: 0, saturation: 0, lightness: 0 };
  const w = { x: 0, y: 0, luma: 0 };
  return {
    lut: null,
    temperature: z,
    tint: z,
    saturation: z,
    exposure: z,
    contrast: z,
    highlights: z,
    shadows: z,
    whites: z,
    blacks: z,
    brilliance: z,
    sharpen: z,
    clarity: z,
    vignette: z,
    fade: z,
    grain: z,
    hsl: [hsl, hsl, hsl, hsl, hsl, hsl, hsl, hsl],
    curves: { luma: [], r: [], g: [], b: [] },
    wheels: { lift: w, gamma: w, gain: w, offset: w },
  };
}

/** "+" on a media card: add at the playhead on the main track (or audio track). */
export async function addMedia(
  a: MediaAsset,
  target: TrackTarget = { type: a.kind === 'audio' ? 'auto' : 'main' },
  at = playhead(),
): Promise<void> {
  const clip = newMediaClip(a);
  if (await run({ type: 'insertClips', at: Math.round(Math.max(0, at)), track: target, clips: [clip] }))
    select([clip.id]);
}

/** Adds the selected media-bin assets to the timeline back to back at the playhead. */
export async function addMediaSelection(): Promise<void> {
  let at = playhead();
  for (const id of ui.mediaSelection) {
    const m = project.media[id];
    if (!m) continue;
    await addMedia(m, undefined, at);
    at += m.kind === 'image' ? 5 * FLICKS_PER_SECOND : Math.max(m.info.duration, frameDuration(fps()));
  }
}

/**
 * Removes media-bin assets. Media used on the timeline takes its clips with
 * it, so that case asks first (one undo step either way).
 */
export async function removeMedia(idsToRemove: string[]): Promise<void> {
  const list = idsToRemove.filter((id) => project.media[id]);
  if (!list.length) return;
  const used = list.filter((id) =>
    Object.values(project.clips).some(
      (c) => (c.kind.type === 'media' && c.kind.media === id) || (c.kind.type === 'sticker' && c.kind.media === id),
    ),
  );
  if (used.length) {
    const name = list.length === 1 ? `"${project.media[list[0] ?? '']?.name ?? ''}"` : `${list.length} items`;
    const ok = await askConfirm(
      'Remove media',
      `${name} ${used.length === 1 && list.length === 1 ? 'is' : 'are'} used on the timeline. Removing ${list.length === 1 ? 'it' : 'them'} also deletes the clips that use ${list.length === 1 ? 'it' : 'them'}.`,
      { ok: 'Remove', danger: true },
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
    toast('Sound effects are loaded from the app bundle in the desktop build');
    return;
  }
  const [a] = await importMedia([`asset://${file}`]);
  if (a) await addMedia(a, target, at);
}

export async function addEffectClip(effectId: string, at = playhead()): Promise<void> {
  const def = catalog.effects.find((e) => e.id === effectId);
  const clip: Clip = {
    id: uuidv7(),
    name: def?.name ?? effectId,
    start: 0,
    duration: secondsToFlicks(def?.defaultDuration ?? 3),
    enabled: true,
    kind: { type: 'effect', effect: { effectId, enabled: true, params: {}, colors: {} } },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
  if (await run({ type: 'insertClips', at: Math.round(Math.max(0, at)), track: { type: 'auto' }, clips: [clip] }))
    select([clip.id]);
}

export async function addFilterClip(filterId: string, at = playhead()): Promise<void> {
  const def = catalog.filters.find((e) => e.id === filterId);
  const clip: Clip = {
    id: uuidv7(),
    name: def?.name ?? filterId,
    start: 0,
    duration: secondsToFlicks(3),
    enabled: true,
    kind: { type: 'filter', filter: { filterId, intensity: { base: 1 } } },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
  if (await run({ type: 'insertClips', at: Math.round(Math.max(0, at)), track: { type: 'auto' }, clips: [clip] }))
    select([clip.id]);
}

export async function addAdjustmentClip(at = playhead()): Promise<void> {
  const clip: Clip = {
    id: uuidv7(),
    name: 'Adjustment',
    start: 0,
    duration: secondsToFlicks(5),
    enabled: true,
    kind: { type: 'adjustment', adjustment: emptyAdjust() },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
  if (await run({ type: 'insertClips', at: Math.round(Math.max(0, at)), track: { type: 'auto' }, clips: [clip] }))
    select([clip.id]);
}

export async function addSticker(stickerId: string, at = playhead()): Promise<void> {
  const st = catalog.stickers.find((s) => s.id === stickerId);
  const anim = st?.animation ?? null;
  const clip: Clip = {
    id: uuidv7(),
    name: st?.glyph ?? 'Sticker',
    start: 0,
    duration: secondsToFlicks(3),
    enabled: true,
    kind: {
      type: 'sticker',
      stickerId,
      media: null,
      visual: {
        position: { base: { x: 0, y: 0 } },
        scale: { base: { x: 0.6, y: 0.6 } },
        uniformScale: true,
        rotation: { base: 0 },
        opacity: { base: 1 },
        blendMode: 'normal',
        crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
        flipH: false,
        flipV: false,
        rotate90: 0,
      },
      animation: {
        in: null,
        out: null,
        combo: anim ? { presetId: anim, duration: secondsToFlicks(1.2) } : null,
        loop: null,
      },
    },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
  if (await run({ type: 'insertClips', at: Math.round(Math.max(0, at)), track: { type: 'auto' }, clips: [clip] }))
    select([clip.id]);
}

/** Adds a transition at the cut nearest the playhead on the main track (or after the selected clip). */
export async function addTransition(kindId: string): Promise<void> {
  const def = catalog.transitions.find((x) => x.id === kindId);
  const dur = secondsToFlicks(def?.defaultDuration ?? 0.5);
  const sel = selectedClips()[0];
  const trackId = sel?.trackId ?? mainTrack()?.id;
  if (!trackId) return;
  const list = clipsOf(trackId);
  let best: ClipState | undefined = sel && list[list.indexOf(sel) + 1] ? sel : undefined;
  if (!best) {
    const t = playhead();
    let bd = Infinity;
    for (let i = 0; i + 1 < list.length; i++) {
      const c = list[i];
      if (!c) continue;
      const d = Math.abs(c.start + c.duration - t);
      if (d < bd) {
        bd = d;
        best = c;
      }
    }
  }
  if (!best) {
    toast('Add a second clip to use transitions');
    return;
  }
  if (
    await run({
      type: 'setTransition',
      clip: best.id,
      transition: { kindId, duration: dur, ease: 'linear', params: {} },
    })
  )
    setUi('selectedTransition', best.id);
}

/** Adds an effect to the selected clip's stack (or as an effect clip). */
export async function applyEffect(effectId: string): Promise<void> {
  const c = selectedClips().find((x) => x.kind.type === 'media' || x.kind.type === 'text');
  if (!c) return addEffectClip(effectId);
  const k = c.kind;
  if (k.type !== 'media' && k.type !== 'text') return;
  await run({
    type: 'setClipProps',
    id: c.id,
    patch: { kind: { effects: [...k.effects, { effectId, enabled: true, params: {}, colors: {} }] } },
  });
}

export async function applyFilter(filterId: string): Promise<void> {
  const c = selectedClips().find((x) => x.kind.type === 'media');
  if (!c) return addFilterClip(filterId);
  await run({ type: 'setClipProps', id: c.id, patch: { kind: { filter: { filterId, intensity: { base: 1 } } } } });
}

// ---------------------------------------------------------------- markers & toggles

export async function addMarker(): Promise<void> {
  await run({
    type: 'addMarker',
    marker: { id: uuidv7(), time: Math.round(Math.max(0, playhead())), color: '#22d3d8', label: '' },
  });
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

export function zoom(factor: number, anchorX?: number): void {
  const next = Math.max(2, Math.min(4000, ui.pxPerSec * factor));
  const ax = anchorX ?? 0;
  const tAtAnchor = (ui.scrollX + ax) / ui.pxPerSec;
  setUi({ pxPerSec: next, scrollX: Math.max(0, tAtAnchor * next - ax) });
}

let viewportWidth = 1000;
export function setTimelineViewportWidth(w: number): void {
  viewportWidth = w;
}
export function zoomFit(): void {
  const secs = Math.max(5, duration() / FLICKS_PER_SECOND);
  setUi({ pxPerSec: Math.max(2, (viewportWidth - 80) / secs), scrollX: 0 });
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
      if (!applyResult(r)) loadSnapshot(await api().snapshot(), r.rev);
      pruneSelection();
      toast('Multicam clip created. Press 1–9 to switch angles.');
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
    toast('Select a video or audio clip first', 'error');
    return;
  }
  await serial(async () => {
    try {
      toast(`${label}…`);
      const r = await f(c.id);
      if (r.result && !applyResult(r.result)) loadSnapshot(await api().snapshot(), r.result.rev);
      pruneSelection();
      toast(done(r.amount));
    } catch (e) {
      toast(String(e).replace(/^Error: /, ''), 'error');
    }
  });
}

/** Splits the selected clip at every shot change. */
export function splitAtScenes(sensitivity = 0.5): Promise<void> {
  return smartEdit(
    'Detecting scene changes',
    (id) => api().splitAtScenes(id, sensitivity),
    (n) => (n ? `Split at ${n} scene change${n === 1 ? '' : 's'}` : 'No scene changes found'),
  );
}

/** Removes silent stretches from the selected clip (ripple). */
export function removeSilences(noiseDb = -38, minSecs = 0.6, padding = 0.15): Promise<void> {
  return smartEdit(
    'Detecting silences',
    (id) => api().removeSilences(id, noiseDb, minSecs, padding),
    (s) => (s > 0 ? `Removed ${s.toFixed(1)} s of silence` : 'No silences found'),
  );
}
