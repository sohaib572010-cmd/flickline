// Duplicates of clips: fresh ids, same times, no links to the originals.
import type { Clip, Command, PasteLane, PlaceMode, Vec2 } from './ipc/model';
import { floats, shifted } from './insert';
import { sceneAt } from './scene';
import { project, type ClipState } from './store/project';
import { uuidv7 } from './util';

export function copyClip(c: ClipState): Clip {
  return {
    id: uuidv7(),
    name: c.name,
    start: 0,
    duration: c.duration,
    enabled: c.enabled,
    kind: JSON.parse(JSON.stringify(c.kind)) as Clip['kind'],
    attachedTo: null,
    link: null,
    transitionOut: null,
  };
}

/** Copies in place, to be shifted on the canvas by a normalised offset. */
export function arrangeCopies(clips: ClipState[]): { ids: string[]; commands: (d: Vec2) => Command[] } {
  const made = clips.map((c) => ({ at: c.start, clip: copyClip(c) }));
  return {
    ids: made.map((m) => m.clip.id),
    commands: (d) =>
      made.map(({ at, clip }) => ({
        type: 'insertClips',
        at,
        track: { type: 'auto' },
        clips: [shifted(clip, d)],
      })),
  };
}

// ---------------------------------------------------------------- clipboard

/** Clips as they were, with the groups they formed. */
export interface Copied {
  clips: ClipState[];
  groups: string[][];
}

export function clipboardOf(clips: ClipState[]): Copied | null {
  if (!clips.length) return null;
  const ids = new Set(clips.map((c) => c.id));
  const data: Copied = {
    clips,
    groups: project.groups.map((g) => g.clips.filter((id) => ids.has(id))).filter((g) => g.length > 1),
  };
  return JSON.parse(JSON.stringify(data)) as Copied;
}

/** Puts copies at `at`: tracks, links, groups and the transitions between them are kept. */
export function pasteCommand(data: Copied, at: number, mode: PlaceMode): { command: Command; ids: string[] } {
  const t0 = Math.min(...data.clips.map((c) => c.start));
  const ids = new Map(data.clips.map((c) => [c.id, uuidv7()]));
  const fresh = (id: string): string => ids.get(id) ?? id;
  // A text or sticker right on top of its original would look like nothing happened.
  const here = sceneAt(at);
  const covered = data.clips.some(
    (c) =>
      floats(c) &&
      here.some(
        (l) =>
          l.clip.kind.type === c.kind.type &&
          'visual' in l.clip.kind &&
          'visual' in c.kind &&
          JSON.stringify(l.clip.kind.visual.position) === JSON.stringify(c.kind.visual.position),
      ),
  );
  const d = covered ? { x: 0.08, y: 0.08 } : { x: 0, y: 0 };
  const lanes: PasteLane[] = [...new Set(data.clips.map((c) => c.trackId))].map((track) => {
    const list = data.clips.filter((c) => c.trackId === track).sort((a, b) => a.start - b.start);
    return {
      track,
      clips: list.map((c, i): Clip => {
        const { trackId: _, ...clip } = c;
        const joined = list[i + 1]?.start === c.start + c.duration;
        const copy: Clip = {
          ...clip,
          id: fresh(c.id),
          start: c.start - t0,
          attachedTo: null,
          transitionOut: joined ? c.transitionOut : null,
        };
        return floats(c) ? shifted(copy, d) : copy;
      }),
    };
  });
  return {
    command: { type: 'pasteClips', at, lanes, groups: data.groups.map((g) => g.map(fresh)), mode },
    ids: data.clips.map((c) => fresh(c.id)),
  };
}
