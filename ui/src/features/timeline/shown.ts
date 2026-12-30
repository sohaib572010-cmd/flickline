// What the timeline shows: the project, or the project as the running gesture
// would leave it.
import { unwrap } from 'solid-js/store';
import type { Preview } from '../../core/live';
import type { ClipState, ProjectState } from '../../core/store/project';
import { TRACK_GAP, rowH, type LayoutTrack } from './geometry';

export interface Shown {
  /** Clips of a track, sorted by start. */
  clips: (track: string) => readonly ClipState[];
  clip(id: string): ClipState | undefined;
  /** Rows of tracks that do not exist yet, as lines between the others. */
  extra: LayoutTrack[];
}

const byStart = (a: ClipState, b: ClipState): number => a.start - b.start;

/** `project` as stored. Reads plain objects: painting must not go through store proxies. */
export function shownProject(project: ProjectState): Shown {
  const p = unwrap(project);
  const lists = new Map<string, ClipState[]>();
  return {
    clips(track) {
      let l = lists.get(track);
      if (!l) lists.set(track, (l = (p.tracks[track]?.clipIds ?? []).flatMap((id) => p.clips[id] ?? [])));
      return l;
    },
    clip: (id) => p.clips[id],
    extra: [],
  };
}

export function shownPreview(project: ProjectState, v: Preview, rows: readonly LayoutTrack[]): Shown {
  const p = unwrap(project);
  const moved = new Map<string, ClipState>();
  for (const [id, pl] of v.placements) {
    const body = v.changed.get(id) ?? p.clips[id];
    if (body) moved.set(id, { ...body, start: pl.start, duration: pl.duration, trackId: pl.track });
  }
  for (const [id, c] of v.changed) {
    const old = p.clips[id];
    if (!moved.has(id) && old) moved.set(id, { ...c, trackId: old.trackId });
  }
  const lists = new Map<string, ClipState[]>();
  const add = new Map<string, ClipState[]>();
  for (const c of moved.values()) add.set(c.trackId, [...(add.get(c.trackId) ?? []), c]);
  const at = (track: string): ClipState[] => {
    let l = lists.get(track);
    if (!l) {
      l = (p.tracks[track]?.clipIds ?? []).flatMap((id) =>
        moved.has(id) || v.removed.has(id) ? [] : (p.clips[id] ?? []),
      );
      const more = add.get(track);
      if (more) l = [...l, ...more].sort(byStart);
      lists.set(track, l);
    }
    return l;
  };
  // New tracks show as lines, so that nothing jumps under the pointer.
  const extra: LayoutTrack[] = [];
  const known = new Map(rows.map((r) => [r.id, r]));
  let y = (rows[0]?.y ?? 0) - TRACK_GAP;
  for (const t of v.tracks ?? []) {
    const row = known.get(t.id);
    if (row) y = row.y + rowH(row);
    else extra.push({ id: t.id, kind: t.kind, isMain: t.isMain, y, h: TRACK_GAP, virtual: true });
  }
  return { clips: at, clip: (id) => (v.removed.has(id) ? undefined : (moved.get(id) ?? p.clips[id])), extra };
}

const GLIDE_MS = 90;

/** Clips that make room slide to their new place instead of jumping. */
export class Glide {
  private readonly m = new Map<string, { from: number; to: number; t0: number }>();
  enabled = false;
  /** Something is still under way: another frame is needed. */
  busy = false;

  at(id: string, to: number, now: number, still: boolean): number {
    const g = this.m.get(id);
    if (!g) {
      this.m.set(id, { from: to, to, t0: -Infinity });
      return to;
    }
    if (g.to !== to) {
      g.from = this.enabled && !still ? this.value(g, now) : to;
      g.t0 = now;
      g.to = to;
    }
    if (g.from !== g.to && now - g.t0 < GLIDE_MS) this.busy = true;
    return this.value(g, now);
  }
  private value(g: { from: number; to: number; t0: number }, now: number): number {
    const k = Math.min(1, (now - g.t0) / GLIDE_MS);
    return k >= 1 ? g.to : g.from + (g.to - g.from) * (1 - (1 - k) ** 3);
  }
  clear(): void {
    this.m.clear();
  }
}
