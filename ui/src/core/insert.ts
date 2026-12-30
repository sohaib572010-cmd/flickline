// Putting something from a panel into the project: which clips it becomes and
// the commands that place them. Used for clicks, drags and dropped files.
import { catalog } from './catalog';
import {
  adjustmentClip,
  attrMask,
  effectClip,
  filterClip,
  newClip,
  newMediaClip,
  newTransition,
  presetTextKind,
  stickerClip,
  templateClips,
  textClip,
  shapeClip,
} from './clips';
import type { Copied } from './copies';
import type { DragPayload } from './dnd';
import { presetById } from './library';
import type { Clip, ClipKind, Command, MediaAsset, PlaceMode, TrackKind, TrackTarget, Vec2 } from './ipc/model';
import { patchAt, replacing } from './path';
import type { AnimV } from './props';
import { canvasH, canvasW, sceneAt } from './scene';
import { clipsOf, fps, mainTrack, project, trackList, type ClipState } from './store/project';
import { t, t as tr } from './i18n';
import { frameDuration, secondsToFlicks } from './time';

/** New clips, ready to be placed; their ids stay the same while they are dragged. */
export interface Insertion {
  label: string;
  clips: { at: number; clip: Clip }[];
  /** They belong together (a text template). */
  group: boolean;
  /** A bundled sound that is imported when it is dropped. */
  sound?: { file: string; name: string; duration: number };
}

export function trackKindOf(c: Pick<Clip, 'kind'>): TrackKind {
  const k = c.kind;
  if (k.type === 'media') return k.audioOnly || project.media[k.media]?.kind === 'audio' ? 'audio' : 'video';
  if (k.type === 'shape') return k.shape === 'background' ? 'video' : 'sticker';
  return k.type === 'compound' ? 'video' : k.type;
}

/**
 * Back to back from 0, sounds on their own. Only the marked part of a file is
 * used, or `part`; files without the wanted `tracks` are left out.
 */
export function mediaInsertion(files: MediaAsset[], o: Pick<DragPayload, 'part' | 'tracks'> = {}): Insertion | null {
  const tracks = o.tracks ?? 'both';
  const assets = files.filter((a) =>
    tracks === 'audio' ? a.info.hasAudio || a.kind === 'audio' : tracks === 'both' || a.kind !== 'audio',
  );
  if (!assets.length) return null;
  const at = { audio: 0, video: 0 };
  const clips = assets.map((a) => {
    const clip = newMediaClip(a, o.part ?? a.marks, tracks);
    const lane = a.kind === 'audio' || tracks === 'audio' ? 'audio' : 'video';
    const start = at[lane];
    at[lane] += clip.duration;
    return { at: start, clip };
  });
  return {
    label:
      assets.length === 1 ? t('Add {name}', { name: assets[0]?.name ?? '' }) : t('Add {n} clips', { n: assets.length }),
    clips,
    group: false,
  };
}

const one = (clip: Clip, label = t('Add {name}', { name: clip.name })): Insertion => ({
  label,
  clips: [{ at: 0, clip }],
  group: false,
});

/** `null`: not something that becomes clips. */
export function insertionOf(p: DragPayload): Insertion | null {
  switch (p.kind) {
    case 'media':
      return mediaInsertion(
        (p.ids ?? [p.id]).flatMap((id) => project.media[id] ?? []),
        p,
      );
    case 'sfx': {
      const s = catalog.sfx.find((x) => x.file === p.id);
      return {
        label: t('Add sound'),
        clips: [],
        group: false,
        sound: { file: p.id, name: s?.name ?? p.id, duration: secondsToFlicks(s?.duration ?? 1) },
      };
    }
    case 'sticker':
      return one(stickerClip(p.id), t('Add sticker'));
    case 'text': {
      const preset = catalog.textPresets.find((x) => x.id === p.id);
      return one(
        preset ? textClip(t('Your text'), presetTextKind(t('Your text'), preset.id)) : textClip(),
        t('Add text'),
      );
    }
    case 'template': {
      const t = templateClips(p.id);
      return t && { label: tr('Add {name}', { name: t.name }), clips: t.clips, group: t.clips.length > 1 };
    }
    case 'effect':
      return one(effectClip(p.id));
    case 'filter':
      return one(filterClip(p.id));
    case 'adjustment':
      return one(adjustmentClip());
    case 'preset': {
      const pr = presetById(p.id);
      if (!pr) return null;
      const data = JSON.parse(JSON.stringify(pr.data)) as unknown;
      if (pr.kind === 'template') return templateInsertion(pr.name, data as Copied);
      if (pr.kind === 'grade' || pr.kind === 'effects') {
        // On its own it becomes an adjustment layer.
        const clip = adjustmentClip();
        const { adjustment, effects } = data as Partial<Extract<ClipKind, { type: 'media' }>>;
        if (clip.kind.type === 'adjustment')
          clip.kind = {
            ...clip.kind,
            ...(adjustment && { adjustment }),
            ...(effects && { effects }),
          };
        return one({ ...clip, name: pr.name });
      }
      const kind = data as ClipKind;
      // A look for media has no picture of its own.
      if (kind.type === 'media' || kind.type === 'compound') return null;
      return one(newClip(pr.name, secondsToFlicks(3), kind));
    }
    case 'shape':
      return one(shapeClip(p.id));
    case 'transition':
      return null;
  }
}

/** The clips of a saved template, with ids of their own. */
function templateInsertion(name: string, data: Copied): Insertion | null {
  if (!Array.isArray(data.clips) || !data.clips.length) return null;
  const t0 = Math.min(...data.clips.map((c) => c.start));
  return {
    label: t('Add {name}', { name }),
    clips: data.clips.map((c) => ({ at: c.start - t0, clip: newClip(c.name, c.duration, c.kind) })),
    group: data.clips.length > 1,
  };
}

/** Commands that put it on the timeline from `at`; one gesture, one undo step. */
export function placeCommands(ins: Insertion, at: number, target: TrackTarget, mode: PlaceMode = 'auto'): Command[] {
  const out: Command[] = [];
  const base = Math.max(0, Math.round(at));
  for (const kind of new Set(ins.clips.map((c) => trackKindOf(c.clip)))) {
    const list = ins.clips.filter((c) => trackKindOf(c.clip) === kind);
    // Only pictures go on the main track; a named track must be of the kind,
    // new tracks are made for the first kind only.
    let track: TrackTarget = target;
    if (target.type === 'main' && kind !== 'video') track = { type: 'auto' };
    else if (target.type === 'existing' && project.tracks[target.id]?.kind !== kind) track = { type: 'auto' };
    else if ((target.type === 'newAbove' || target.type === 'newBelow') && out.length) track = { type: 'auto' };
    // Neighbours in time go together, so that ripple and overwrite see one stretch.
    let run: Clip[] = [];
    let from = 0;
    let end = -1;
    const flush = (): void => {
      if (run.length) out.push({ type: 'insertClips', at: base + from, track, clips: run, mode });
      run = [];
    };
    for (const { at: t, clip } of list) {
      if (t !== end) {
        flush();
        from = t;
      }
      run.push(clip);
      end = t + clip.duration;
    }
    flush();
  }
  if (ins.group) out.push({ type: 'group', ids: ins.clips.map((c) => c.clip.id) });
  return out;
}

/** The clip with its picture moved by `d` (canvas halves). */
export function shifted(clip: Clip, d: Vec2): Clip {
  if (!('visual' in clip.kind) || (!d.x && !d.y)) return clip;
  const pos = clip.kind.visual.position as AnimV;
  const add = (v: Vec2): Vec2 => ({ x: v.x + d.x, y: v.y + d.y });
  const position = {
    base: add(pos.base),
    keyframes: (pos.keyframes ?? []).map((k) => ({ ...k, value: add(k.value) })),
  };
  return { ...clip, kind: { ...clip.kind, visual: { ...clip.kind.visual, position } } } as Clip;
}

/** Texts, stickers and shapes: small things that lie on the picture. */
export const floats = (c: Pick<Clip, 'kind'>): boolean =>
  c.kind.type === 'text' || c.kind.type === 'sticker' || (c.kind.type === 'shape' && c.kind.shape !== 'background');

/** A spot near the middle that no other text or sticker occupies: 4 % further for each. */
export function cascade(clip: Clip, at: number): Clip {
  if (!floats(clip)) return clip;
  const taken = sceneAt(at).filter((l) => floats(l.clip));
  const w = canvasW();
  const h = canvasH();
  for (let i = 0; i < 12; i++) {
    const x = w * (0.5 + i * 0.04);
    const y = h * (0.5 + i * 0.04);
    if (!taken.some((l) => Math.abs(l.cx - x) < w * 0.01 && Math.abs(l.cy - y) < h * 0.01))
      return shifted(clip, { x: i * 0.08, y: i * 0.08 });
  }
  return clip;
}

// ---------------------------------------------------------------- onto clips

/** Adds an effect to a clip's own stack, or sets its filter. */
export function lookCommand(p: DragPayload, c: ClipState): Command | null {
  const k = c.kind;
  if (p.kind === 'effect' && (k.type === 'adjustment' || ('visual' in k && k.type !== 'caption')))
    return {
      type: 'setClipProps',
      id: c.id,
      patch: { kind: { effects: [...(k.effects ?? []), { effectId: p.id, enabled: true, params: {}, colors: {} }] } },
    };
  if (p.kind === 'filter' && (k.type === 'media' || k.type === 'compound'))
    return {
      type: 'setClipProps',
      id: c.id,
      patch: { kind: { filter: { filterId: p.id, intensity: { base: 1 } } } },
    };
  if (p.kind === 'preset') {
    const pr = presetById(p.id);
    if (!pr || pr.kind === 'template') return null;
    const data = pr.data as Partial<Extract<ClipKind, { type: 'media' }>>;
    if (pr.kind === 'effects')
      return k.type === 'adjustment' || ('visual' in k && k.type !== 'caption')
        ? { type: 'setClipProps', id: c.id, patch: { kind: { effects: data.effects ?? [] } } }
        : null;
    if (pr.kind === 'grade') {
      if (k.type !== 'media' && k.type !== 'compound' && k.type !== 'adjustment') return null;
      return {
        type: 'setClipProps',
        id: c.id,
        patch: {
          kind: {
            adjustment: replacing(k.adjustment, data.adjustment),
            ...(k.type !== 'adjustment' && { filter: replacing(k.filter, data.filter ?? null) }),
          },
        },
      };
    }
    if (data.type !== k.type) return null;
    return {
      type: 'pasteAttributes',
      ids: [c.id],
      source: newClip(pr.name, c.duration, data as ClipKind),
      // A text style keeps the text where and as large as it is.
      mask:
        pr.kind === 'text'
          ? { ...attrMask(false), textStyle: true, animation: true, effects: true }
          : { ...attrMask(true), speed: false, audio: false },
    };
  }
  return null;
}

/** The same for all of `clips` that can take it. */
export const lookCommands = (p: DragPayload, clips: ClipState[]): Command[] =>
  clips.filter((c) => !project.tracks[c.trackId]?.locked).flatMap((c) => lookCommand(p, c) ?? []);

export interface Cut {
  /** The clip before the cut, which carries the transition. */
  left: ClipState;
  time: number;
  track: string;
}

/** Cuts between two touching clips, optionally of one track. */
export function cuts(track?: string): Cut[] {
  return trackList()
    .filter((t) => t.kind === 'video' && !t.locked && (!track || t.id === track))
    .flatMap((t) => {
      const list = clipsOf(t.id);
      return list.flatMap((c, i) => {
        const next = list[i + 1];
        const time = c.start + c.duration;
        return next && Math.abs(next.start - time) < frameDuration(fps()) / 2 ? [{ left: c, time, track: t.id }] : [];
      });
    });
}

/** The cut closest to `at`, on the main track unless another is given. */
export function nearestCut(at: number, track = mainTrack()?.id): Cut | null {
  let best: Cut | null = null;
  for (const c of cuts(track)) if (!best || Math.abs(c.time - at) < Math.abs(best.time - at)) best = c;
  return best;
}

export const transitionCommand = (kindId: string, cut: Cut): Command => ({
  type: 'setTransition',
  clip: cut.left.id,
  transition: cut.left.transitionOut ? { ...cut.left.transitionOut, kindId, params: {} } : newTransition(kindId),
});

/** `setClipProps` that writes one value. */
export const propCommand = (id: string, path: string, value: unknown): Command => ({
  type: 'setClipProps',
  id,
  patch: patchAt(path, value),
});
