// Captions: new clips, timing helpers and the actions behind the captions panel.
import { createSignal } from 'solid-js';
import { run, seek } from './actions';
import { api } from './ipc';
import type { CaptionClip, Clip, ClipTime, Command, Cue } from './ipc/model';
import { playhead } from './store/playback';
import { clipsOf, fps, project, trackList, type ClipState } from './store/project';
import { select, setUi, toast } from './store/ui';
import { FLICKS_PER_SECOND, frameDuration, secondsToFlicks, snapToFrame } from './time';
import { t } from './i18n';
import { uuidv7 } from './util';

/** More characters per second than this are hard to read. */
export const FAST_READING = 21;

const black = { r: 0, g: 0, b: 0, a: 1 };
const white = { r: 1, g: 1, b: 1, a: 1 };

const freshCaption = (): CaptionClip => ({
  text: '',
  style: {
    fontFamily: 'Sans',
    fontSize: 54,
    bold: false,
    italic: false,
    underline: false,
    strikethrough: false,
    case: 'default',
    color: white,
    gradient: null,
    gradientAngle: 90,
    gradientStops: [],
    textOpacity: 1,
    wrapWidth: 0.86,
    boxHeight: null,
    direction: 'auto',
    orientation: 'horizontal',
    curve: 0,
    stroke2: { enabled: false, color: white, width: 6 },
    letterSpacing: 0,
    lineSpacing: 1.2,
    align: 'center',
    valign: 'middle',
    stroke: { enabled: true, color: black, width: 6 },
    background: { enabled: false, color: black, opacity: 1, roundness: 0.2, paddingX: 24, paddingY: 12 },
    shadow: { enabled: false, color: black, opacity: 0.6, blur: 8, distance: 6, angle: 45 },
    glow: { enabled: false, color: { r: 0.13, g: 0.83, b: 0.85, a: 1 }, intensity: 0.8, radius: 16 },
    presetId: null,
  },
  visual: {
    position: { base: { x: 0, y: 0.75 } },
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
  spans: [],
  animation: { in: null, out: null, combo: null, loop: null },
  highlight: null,
  wordTimes: [],
});

export type CaptionState = ClipState & { kind: Extract<Clip['kind'], { type: 'caption' }> };
const isCaption = (c: ClipState): c is CaptionState => c.kind.type === 'caption';

/** All captions in time order. */
export const captionList = (): CaptionState[] => {
  const tracks = trackList().filter((t) => t.kind === 'caption');
  const all = tracks.flatMap((t) => clipsOf(t.id)).filter(isCaption);
  return tracks.length > 1 ? all.sort((a, b) => a.start - b.start) : all;
};

/** A caption looking like the ones that are there already. */
export function captionClip(text: string, start: number, duration: number, like?: CaptionState): Clip {
  const from = like?.kind;
  const base = freshCaption();
  return {
    id: uuidv7(),
    name: text.split('\n')[0]?.slice(0, 32) ?? '',
    start,
    duration,
    enabled: true,
    kind: {
      type: 'caption',
      ...base,
      ...(from && {
        style: from.style,
        visual: from.visual,
        animation: from.animation,
        highlight: from.highlight,
      }),
      text,
    },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
}

// ---------------------------------------------------------------- pure helpers

export interface Timed {
  id: string;
  start: number;
  duration: number;
}

export const charsPerSecond = (text: string, duration: number): number =>
  text.replace(/\s+/g, ' ').trim().length / Math.max(0.001, duration / FLICKS_PER_SECOND);

/** Moves all by `delta`, but none before zero. */
export function shifted(list: Timed[], delta: number): Timed[] {
  const by = Math.max(delta, -Math.min(...list.map((c) => c.start)));
  return list.map((c) => ({ ...c, start: c.start + by }));
}

/** Scales times around the first caption so the last one ends at `end`. */
export function stretched(list: Timed[], end: number): Timed[] {
  const from = Math.min(...list.map((c) => c.start));
  const to = Math.max(...list.map((c) => c.start + c.duration));
  if (end <= from || to <= from) return list;
  const f = (end - from) / (to - from);
  return list.map((c) => ({
    ...c,
    start: Math.round(from + (c.start - from) * f),
    duration: Math.round(c.duration * f),
  }));
}

/** Ends captions early enough to leave `gap` before the next one. */
export function spaced(list: Timed[], gap: number, frame: number): Timed[] {
  const s = [...list].sort((a, b) => a.start - b.start);
  return s.map((c, i) => {
    const next = s[i + 1];
    if (!next) return c;
    const room = next.start - gap - c.start;
    return c.duration <= room ? c : { ...c, duration: Math.max(frame, room) };
  });
}

/** Breaks lines so none is longer than `max` characters (words stay whole). */
export function wrapped(text: string, max: number): string {
  return text
    .split(/\s+/)
    .filter(Boolean)
    .reduce<string[]>((lines, w) => {
      const last = lines[lines.length - 1];
      if (last !== undefined && `${last} ${w}`.length <= max) lines[lines.length - 1] = `${last} ${w}`;
      else lines.push(w);
      return lines;
    }, [])
    .join('\n');
}

// ---------------------------------------------------------------- actions

/** The row of the captions panel that should take the keyboard, and where. */
export const [captionFocus, focusCaption] = createSignal<{ id: string; at: number } | null>(null, { equals: false });

/** The scalar offset the model counts in. */
const scalar = (text: string, utf16: number): number => Array.from(text.slice(0, utf16)).length;

const nearest = (t: number): CaptionState | undefined => {
  const list = captionList();
  return list.filter((c) => c.start <= t).pop() ?? list[0];
};

export async function addCaption(at = playhead()): Promise<void> {
  const start = snapToFrame(at, fps());
  const list = captionList();
  const over = list.find((c) => c.start <= start && start < c.start + c.duration);
  setUi('leftTab', 'captions');
  if (over) {
    select([over.id]);
    focusCaption({ id: over.id, at: over.kind.text.length });
    return;
  }
  const next = list.find((c) => c.start > start);
  const room = next ? next.start - start : Infinity;
  const c = captionClip('', 0, Math.min(room, secondsToFlicks(2)), nearest(start));
  if (await run({ type: 'insertClips', at: start, track: { type: 'auto' }, clips: [c] })) {
    select([c.id]);
    focusCaption({ id: c.id, at: 0 });
  }
}

/** Goes on to the caption after `c`, making one if there is none close by. */
export async function continueAfter(c: CaptionState): Promise<void> {
  const end = c.start + c.duration;
  const next = captionList().find((x) => x.start >= end);
  if (next && next.start - end < secondsToFlicks(1)) {
    focusCaption({ id: next.id, at: next.kind.text.length });
    return;
  }
  await addCaption(end);
}

export async function splitCaption(c: CaptionState, text: string, at: number): Promise<void> {
  // The playhead decides when it is inside, so splitting works while listening.
  if (!(await run({ type: 'splitCaption', id: c.id, offset: scalar(text, at), at: null }))) return;
  const list = captionList();
  const right = list[list.findIndex((x) => x.id === c.id) + 1];
  if (right) focusCaption({ id: right.id, at: 0 });
}

/** Joins `c` with its neighbour; the caret stays where the texts meet. */
export async function mergeCaption(c: CaptionState, dir: 1 | -1): Promise<void> {
  const list = clipsOf(c.trackId).filter(isCaption);
  const other = list[list.findIndex((x) => x.id === c.id) + dir];
  if (!other) return;
  const first = dir > 0 ? c : other;
  const at = first.kind.text.trimEnd().length;
  if (await run({ type: 'mergeCaptions', ids: [c.id, other.id] })) focusCaption({ id: first.id, at });
}

export async function deleteCaption(c: CaptionState): Promise<void> {
  await run({ type: 'deleteClips', ids: [c.id], ripple: false });
}

/** Applies new times to captions that changed. */
export async function setTimes(before: Timed[], after: Timed[]): Promise<boolean> {
  const old = new Map(before.map((c) => [c.id, c]));
  const items: ClipTime[] = after
    .filter((c) => old.get(c.id)?.start !== c.start || old.get(c.id)?.duration !== c.duration)
    .map(({ id, start, duration }) => ({ id, start, duration }));
  if (!items.length) return false;
  return run({ type: 'setTimes', items });
}

export async function wrapCaptions(list: CaptionState[], max: number): Promise<void> {
  const commands: Command[] = list
    .map((c) => ({ c, text: wrapped(c.kind.text, max) }))
    .filter(({ c, text }) => text !== c.kind.text)
    .map(({ c, text }) => ({ type: 'setClipProps', id: c.id, patch: { kind: { text } } }));
  if (commands.length) await run({ type: 'batch', label: t('Break lines'), commands });
  toast(commands.length ? t('Changed {n} captions', { n: commands.length }) : t('All lines are short enough'));
}

export async function replaceInCaptions(find: string, by: string, matchCase: boolean): Promise<void> {
  if (!find) return;
  const re = new RegExp(find.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), matchCase ? 'gu' : 'giu');
  const commands: Command[] = captionList()
    .map((c) => ({ c, text: c.kind.text.replace(re, () => by) }))
    .filter(({ c, text }) => text !== c.kind.text)
    .map(({ c, text }) => ({ type: 'setClipProps', id: c.id, patch: { kind: { text } } }));
  if (commands.length) await run({ type: 'batch', label: t('Replace in captions'), commands });
  toast(commands.length ? t('Replaced in {n} captions', { n: commands.length }) : t('Nothing found'));
}

/** One caption clip per cue, with the look of `like`. */
export function cueClip(cue: Cue, like?: CaptionState): Clip {
  const c = captionClip(cue.text, 0, cue.end - cue.start, like);
  if (c.kind.type !== 'caption') return c;
  c.kind.spans = cue.spans ?? [];
  c.kind.wordTimes = cue.wordTimes ?? [];
  if (cue.align && cue.align !== 2) {
    // Number-pad place: 7 8 9 top, 4 5 6 middle, 1 2 3 bottom.
    const row = Math.floor((cue.align - 1) / 3);
    c.kind.visual = { ...c.kind.visual, position: { base: { x: 0, y: row === 2 ? -0.75 : row === 1 ? 0 : 0.75 } } };
  }
  return c;
}

export const CAPTION_FILE = /\.(srt|vtt|lrc|ass|ssa)$/i;

/** Imports a caption file as one undo step, with times relative to `offset`. */
export async function importCaptionFile(file: File | string, offset = 0): Promise<void> {
  try {
    const { cues, warnings } =
      typeof file === 'string'
        ? await api().readCaptions(file)
        : await api().parseCaptions(new Uint8Array(await file.arrayBuffer()), file.name.split('.').pop() ?? '');
    if (!cues.length) return toast(t('No captions found in the file'), 'error');
    const like = captionList()[0];
    const clips = cues.map((c) => cueClip(c, like));
    const commands: Command[] = cues.map((c, i) => ({
      type: 'insertClips',
      at: Math.max(0, c.start + offset),
      track: { type: 'auto' },
      clips: clips.slice(i, i + 1),
    }));
    if (!(await run({ type: 'batch', label: t('Import captions'), commands }))) return;
    setUi('leftTab', 'captions');
    if (warnings.length) {
      const at = warnings.map((w) => w.lines.join('/')).join(', ');
      toast(
        t('Imported {n} captions. Blank lines were missing between some cues (check source lines {at})', {
          n: cues.length,
          at,
        }),
        'error',
      );
    } else toast(t('Imported {n} captions', { n: cues.length }));
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
  }
}

export function pickCaptionFile(): void {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = '.srt,.vtt,.lrc,.ass,.ssa';
  input.onchange = () => {
    const f = input.files?.[0];
    if (f) void importCaptionFile(f);
  };
  input.click();
}

export async function exportCaptionFile(format: 'srt' | 'vtt' | 'lrc'): Promise<void> {
  try {
    const saved = await api().exportCaptions(null, format);
    if (saved) toast(t('Saved captions to {saved}', { saved }));
  } catch (e) {
    toast(String(e).replace(/^Error: /, ''), 'error');
  }
}

/** Shows a caption: the playhead goes into it unless it is there already. */
export function showCaption(c: CaptionState): void {
  const t = playhead();
  if (project.clips[c.id] && (t < c.start || t >= c.start + c.duration)) seek(c.start);
}

export const oneFrame = (): number => frameDuration(fps());
