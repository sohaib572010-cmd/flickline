// Gestures on clip edges and cuts: trim, ripple trim, roll, slip, slide and
// the length of a transition.
import type { Command } from '../../../core/ipc/model';
import { clipsOf, project, type ClipState } from '../../../core/store/project';
import { playhead } from '../../../core/store/playback';
import { FLICKS_PER_SECOND } from '../../../core/time';
import {
  fmt,
  fmtDelta,
  frame,
  keyPoints,
  onFrame,
  placeOf,
  secs,
  snapPoints,
  snapping,
  timeAt,
  withPartners,
  type Gesture,
  type Point,
  type Tl,
} from '../view';
import { t } from '../../../core/i18n';
import { beginEdit, useFx } from './run';

export type Edge = 'start' | 'end';

/** Trimming this edge moves the clips after it instead of leaving a gap. */
const ripples = (c: ClipState): boolean => !!project.tracks[c.trackId]?.isMain && !!project.settings?.edit.magnet;

export function trimGesture(tl: Tl, p0: Point, clip: ClipState, edge: Edge, ripple: boolean): Gesture {
  const e0 = edge === 'start' ? clip.start : clip.start + clip.duration;
  const off = e0 - timeAt(p0.x);
  const snap = snapping(snapPoints(withPartners([clip.id]), { extra: keyPoints(clip) }));
  const fx = useFx(tl);
  const held = new Set([clip.id]);
  let asked = clip.duration;
  let last = p0;
  let guide: ReturnType<typeof snap>['at'] = null;

  const draw = (): void => {
    const got = placeOf(clip.id)?.duration ?? asked;
    const limit = Math.abs(got - asked) > frame() / 2;
    const now = edge === 'start' ? clip.start + clip.duration - got : clip.start + got;
    fx.set({
      held,
      guide,
      limit: limit ? { clip: clip.id, edge } : null,
      hud: {
        x: last.x,
        y: last.y,
        text: `${limit ? t('Limit  ') : ''}${fmt(now)}   ${fmtDelta(got - clip.duration)}   ${secs(got)}`,
      },
    });
  };
  const edit = beginEdit(ripple ? t('Ripple trim') : t('Trim'), draw);
  return {
    cursor: 'ew-resize',
    move(p) {
      last = p;
      let t = timeAt(p.x) + off;
      const s = snap([t], p);
      guide = s.at;
      t = s.at ? t + s.delta : onFrame(t);
      t = Math.round(
        edge === 'start'
          ? Math.max(0, Math.min(t, clip.start + clip.duration - frame()))
          : Math.max(t, clip.start + frame()),
      );
      asked = edge === 'start' ? clip.start + clip.duration - t : t - clip.start;
      const cmd: Command = { type: 'trimClip', id: clip.id, edge, newTime: t, ripple, unlinked: p.alt };
      // The picture at the edge that is being cut.
      const stays = ripple || ripples(clip);
      const previewTime = edge === 'end' ? t - frame() / 2 : stays ? clip.start : t;
      edit.update(t === e0 ? [] : [cmd], { layout: true, previewTime: Math.max(0, Math.round(previewTime)) });
      draw();
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** The clip that touches `c` at its `edge`. */
export function neighbour(c: ClipState, edge: Edge): ClipState | null {
  const list = clipsOf(c.trackId);
  const i = list.findIndex((x) => x.id === c.id);
  const n = edge === 'end' ? list[i + 1] : list[i - 1];
  if (!n) return null;
  const gap = edge === 'end' ? n.start - c.start - c.duration : c.start - n.start - n.duration;
  return Math.abs(gap) < frame() / 2 ? n : null;
}

export function rollGesture(tl: Tl, p0: Point, left: ClipState, right: ClipState): Gesture {
  const cut0 = right.start;
  const off = cut0 - timeAt(p0.x);
  const snap = snapping(snapPoints(withPartners([left.id, right.id])));
  const fx = useFx(tl);
  let last = p0;
  let cut = cut0;
  let guide: ReturnType<typeof snap>['at'] = null;
  const draw = (): void => {
    const got = placeOf(right.id)?.start ?? cut;
    const limit = Math.abs(got - cut) > frame() / 2;
    fx.set({
      held: new Set([left.id, right.id]),
      guide,
      limit: limit ? { clip: got < cut ? left.id : right.id, edge: got < cut ? 'end' : 'start' } : null,
      hud: { x: last.x, y: last.y, text: t('Roll  {got}   {cut0}', { got: fmt(got), cut0: fmtDelta(got - cut0) }) },
    });
  };
  const edit = beginEdit(t('Roll edit'), draw);
  return {
    cursor: 'col-resize',
    move(p) {
      last = p;
      const t = timeAt(p.x) + off;
      const s = snap([t], p);
      guide = s.at;
      cut = Math.round(
        Math.max(
          left.start + frame(),
          Math.min(s.at ? t + s.delta : onFrame(t), right.start + right.duration - frame()),
        ),
      );
      edit.update(cut === cut0 ? [] : [{ type: 'rollEdit', left: left.id, right: right.id, cut, unlinked: p.alt }], {
        layout: true,
        previewTime: cut,
      });
      draw();
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** Moves the source under a clip that stays where it is. */
export function slipGesture(tl: Tl, p0: Point, clip: ClipState): Gesture {
  const t0 = timeAt(p0.x);
  const fx = useFx(tl);
  const edit = beginEdit(t('Slip'));
  // Watch the playhead's frame if it is inside, else the first one.
  const at = playhead();
  const previewTime = at >= clip.start && at < clip.start + clip.duration ? at : clip.start;
  return {
    cursor: 'ew-resize',
    move(p) {
      const d = onFrame(timeAt(p.x) - t0);
      edit.update(d ? [{ type: 'slipClip', id: clip.id, delta: Math.round(-d), unlinked: p.alt }] : [], {
        layout: true,
        previewTime,
      });
      fx.set({ held: new Set([clip.id]), hud: { x: p.x, y: p.y, text: t('Slip  {d}', { d: fmtDelta(-d) }) } });
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** Moves a clip between its neighbours, which give and take the time. */
export function slideGesture(tl: Tl, p0: Point, clip: ClipState): Gesture {
  const t0 = timeAt(p0.x);
  const around = [clip, neighbour(clip, 'start'), neighbour(clip, 'end')].flatMap((c) => c?.id ?? []);
  const snap = snapping(snapPoints(withPartners(around)));
  const fx = useFx(tl);
  let last = p0;
  let asked = 0;
  let guide: ReturnType<typeof snap>['at'] = null;
  const draw = (): void => {
    const got = (placeOf(clip.id)?.start ?? clip.start) - clip.start;
    const limit = Math.abs(got - asked) > frame() / 2;
    fx.set({
      held: new Set(around),
      guide,
      limit: limit ? { clip: clip.id, edge: asked > got ? 'end' : 'start' } : null,
      hud: {
        x: last.x,
        y: last.y,
        text: t('Slide  {got}   {got2}', { got: fmt(clip.start + got), got2: fmtDelta(got) }),
      },
    });
  };
  const edit = beginEdit(t('Slide'), draw);
  return {
    cursor: 'grabbing',
    move(p) {
      last = p;
      const d = Math.max(-clip.start, timeAt(p.x) - t0);
      const s = snap([clip.start + d, clip.start + clip.duration + d], p);
      guide = s.at;
      asked = Math.round(s.at ? d + s.delta : onFrame(clip.start + d) - clip.start);
      edit.update(asked ? [{ type: 'slideClip', id: clip.id, delta: asked, unlinked: p.alt }] : [], {
        layout: true,
        previewTime: Math.max(0, clip.start + asked),
      });
      draw();
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** The transition lies centred on the cut: either side pulls both. */
export function transitionGesture(tl: Tl, p0: Point, left: ClipState): Gesture | null {
  const tr = left.transitionOut;
  if (!tr) return null;
  const cut = left.start + left.duration;
  const side = timeAt(p0.x) < cut ? -1 : 1;
  const t0 = timeAt(p0.x);
  const fx = useFx(tl);
  const edit = beginEdit(t('Transition length'));
  return {
    cursor: 'ew-resize',
    move(p) {
      const d = 2 * side * (timeAt(p.x) - t0);
      const duration = Math.round(Math.max(0.1 * FLICKS_PER_SECOND, tr.duration + d));
      edit.update([{ type: 'setTransition', clip: left.id, transition: { ...tr, duration } }], {
        layout: true,
        previewTime: cut,
      });
      const got = tl.shown().clip(left.id)?.transitionOut?.duration ?? duration;
      fx.set({
        hud: { x: p.x, y: p.y, text: t('Transition  {duration}', { duration: secs(Math.min(got, duration)) }) },
      });
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}
