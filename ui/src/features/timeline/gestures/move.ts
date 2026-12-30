// Dragging clips: along time, to other tracks, or as copies (Alt).
import { clipboardOf, pasteCommand } from '../../../core/copies';
import type { Command, PlaceMode, TrackTarget } from '../../../core/ipc/model';
import { livePreview } from '../../../core/live';
import { project, type ClipState } from '../../../core/store/project';
import { select, ui } from '../../../core/store/ui';
import { TRACK_GAP, rowH, type LayoutTrack } from '../geometry';
import {
  fmt,
  fmtDelta,
  onFrame,
  snapPoints,
  snapping,
  timeAt,
  withPartners,
  type Gesture,
  type Ghost,
  type Point,
  type Tl,
} from '../view';
import { t } from '../../../core/i18n';
import { beginEdit, useFx } from './run';

/** How much of a row's border counts as "between the tracks". */
const BORDER = 5;

export interface Lane {
  target: TrackTarget;
  /** The row it lands on, or the height of the line where a new track goes. */
  row?: LayoutTrack;
  insertY?: number;
}

/**
 * Where a clip of `kind` goes at height `y`: a row of its kind, or a new
 * track between two rows. Pictures stay above the main track, sound below.
 */
export function laneAt(rows: readonly LayoutTrack[], y: number, kind: LayoutTrack['kind'], own?: string): Lane | null {
  const main = rows.findIndex((r) => r.isMain);
  const ok = (i: number): boolean => (kind === 'audio' ? i > main : i <= main);
  const between = (i: number): Lane | null => {
    // A new track before row `i`.
    if (kind === 'audio' ? i <= main : i > main) return null;
    const below = rows[i];
    const above = rows[i - 1];
    if (below) return { target: { type: 'newAbove', id: below.id }, insertY: below.y - TRACK_GAP / 2 };
    return above
      ? { target: { type: 'newBelow', id: above.id }, insertY: above.y + rowH(above) + TRACK_GAP / 2 }
      : null;
  };
  if (!rows.length) return null;
  const i = rows.findIndex((r) => y < r.y + rowH(r) + TRACK_GAP / 2);
  if (i < 0) return between(rows.length);
  const r = rows[i];
  if (!r) return null;
  if (r.id === own && y >= r.y - TRACK_GAP / 2) return { target: { type: 'existing', id: r.id }, row: r };
  if (y < r.y + (i === 0 ? 0 : BORDER)) return between(i);
  if (y > r.y + rowH(r) - BORDER) return between(i + 1);
  if (r.kind === kind && !project.tracks[r.id]?.locked) return { target: { type: 'existing', id: r.id }, row: r };
  // Over a track of another kind: next to it, if clips of this kind may go there.
  if (!ok(i)) return null;
  return between(y < r.y + rowH(r) / 2 ? i : i + 1);
}

/** Place mode as the button and the held keys want it. */
export const modeOf = (p: Point): PlaceMode => (p.shift ? (p.alt ? 'overwrite' : 'insert') : ui.placeMode);

export function moveGesture(tl: Tl, p0: Point, clip: ClipState): Gesture | null {
  const free = (id: string): boolean => !project.tracks[project.clips[id]?.trackId ?? '']?.locked;
  const ids = [clip.id, ...ui.selection.filter((id) => id !== clip.id && project.clips[id])].filter(free);
  if (ids[0] !== clip.id) return null;
  const clips = ids.flatMap((id) => project.clips[id] ?? []);
  const first = Math.min(...clips.map((c) => c.start));
  const t0 = timeAt(p0.x);
  const partners = withPartners(ids);
  const held = new Set(ids);
  const edges = [...new Set(clips.flatMap((c) => [c.start, c.start + c.duration]))].slice(0, 200);
  const snapMove = snapping(snapPoints(partners));
  // A copy can snap to its original as well.
  const snapCopy = snapping(snapPoints(new Set()));
  const kind = tl.row(clip.trackId)?.kind ?? 'video';
  const grab = p0.y - (tl.row(clip.trackId)?.y ?? p0.y);

  let copy: ReturnType<typeof pasteCommand> | null = null;
  const fx = useFx(tl);
  const edit = beginEdit(t('Move clip'));
  let dup = false;

  const step = (p: Point): void => {
    dup = p.alt && !p.shift;
    let d = Math.max(-first, timeAt(p.x) - t0);
    const s = (dup ? snapCopy : snapMove)(
      edges.map((e) => e + d),
      p,
    );
    d = s.at ? d + s.delta : onFrame(clip.start + d) - clip.start;
    d = Math.round(Math.max(-first, d));

    const lane = laneAt(tl.rows(), p.y, kind, clip.trackId);
    const track = lane && !(lane.target.type === 'existing' && lane.target.id === clip.trackId) ? lane.target : null;
    const mode = modeOf(p);
    const commands: Command[] = [];
    if (dup) {
      const data = clipboardOf(clips);
      if (data) copy ??= pasteCommand(data, first, mode);
      if (copy?.command.type === 'pasteClips') commands.push({ ...copy.command, at: first + d, mode });
      const main = copy?.ids[0];
      if (copy && main && track) commands.push({ type: 'moveClips', ids: copy.ids, delta: 0, track, mode });
    } else if (d || track) commands.push({ type: 'moveClips', ids, delta: d, track, mode });
    edit.update(commands, { layout: true });

    // The clips in the hand follow the pointer at once; the rest is the backend's answer.
    const same = tl.rows().filter((r) => r.kind === kind);
    const shift = lane?.row ? same.indexOf(lane.row) - same.findIndex((r) => r.id === clip.trackId) : 0;
    const ghosts = clips.flatMap((c): Ghost[] => {
      const own = tl.row(c.trackId);
      if (!own) return [];
      const to = own.kind === kind ? (same[same.indexOf(own) + shift] ?? own) : own;
      const y = c === clip && lane?.insertY !== undefined ? p.y - Math.min(grab, own.h) : to.y;
      return [{ clip: c, start: c.start + d, duration: c.duration, y, h: to.h }];
    });
    const what = dup ? t('Copy  ') : mode === 'insert' ? t('Insert  ') : mode === 'overwrite' ? t('Overwrite  ') : '';
    fx.set({
      held: dup ? new Set() : held,
      ghosts,
      guide: s.at,
      insertY: lane?.insertY ?? null,
      hud: { x: p.x, y: p.y, text: `${what}${fmt(clip.start + d)}   ${fmtDelta(d)}` },
    });
  };
  return {
    cursor: 'grabbing',
    scroll: 'xy',
    move: step,
    end() {
      const made = dup ? copy?.ids : null;
      void edit.commit().then((ok) => {
        fx.clear();
        if (ok && made) select(made.filter((id) => project.clips[id]));
      });
    },
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** The clip's place in the preview equals where it is held (no need to show both). */
export const landsAt = (g: Ghost, y: number): boolean => {
  const p = livePreview()?.placements.get(g.clip.id);
  return !!p && Math.abs(p.start - g.start) < 1000 && y === g.y;
};
