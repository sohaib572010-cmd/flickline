// Gestures of the ruler: playhead, markers, the in/out range. And panning.
import { pause, seek } from '../../../core/actions';
import { api } from '../../../core/ipc';
import type { Marker } from '../../../core/ipc/model';
import { playhead, playing } from '../../../core/store/playback';
import { setUi, ui } from '../../../core/store/ui';
import { fmt, fmtDelta, onFrame, secs, snapPoints, snapping, timeAt, type Gesture, type Point, type Tl } from '../view';
import { t, t as tr } from '../../../core/i18n';
import { beginEdit, useFx } from './run';

export function scrubGesture(p0: Point, tl: Tl): Gesture {
  if (ui.sourcePreviewId) setUi('sourcePreviewId', null);
  const from = playhead();
  if (playing()) pause();
  const snap = snapping(snapPoints(new Set(), { playhead: false }));
  const fx = useFx(tl);
  const go = (p: Point): void => {
    const t = Math.max(0, timeAt(p.x));
    // Shift: from cut to cut.
    const s = p.shift ? snap([t], p) : { delta: 0, at: null };
    seek(s.at ? s.at.t : t, true);
    fx.set({ guide: s.at });
  };
  go(p0);
  return {
    move: go,
    end() {
      fx.clear();
      api().seek(playhead(), false);
    },
    cancel() {
      fx.clear();
      seek(from);
    },
  };
}

/** Drags a marker, or the end of one that covers a stretch. */
export function markerGesture(tl: Tl, p0: Point, marker: Marker, part: 'start' | 'end'): Gesture {
  const at = marker.time + (part === 'end' ? (marker.duration ?? 0) : 0);
  const off = at - timeAt(p0.x);
  const len = marker.duration ?? 0;
  const mine = (t: number): boolean => t === marker.time || (len > 0 && t === marker.time + len);
  const snap = snapping(
    snapPoints(new Set()).filter((s) => !(mine(s.t) && s.label.startsWith(marker.label || t('Marker')))),
  );
  const fx = useFx(tl);
  const edit = beginEdit(t('Move marker'));
  let next = marker;
  return {
    cursor: 'ew-resize',
    move(p) {
      const t = Math.max(0, timeAt(p.x) + off);
      const s = snap([t], p);
      const to = Math.round(s.at ? s.at.t : onFrame(t));
      next = part === 'end' ? { ...marker, duration: Math.max(0, to - marker.time) } : { ...marker, time: to };
      edit.update([{ type: 'updateMarker', marker: next }]);
      fx.set({
        guide: s.at,
        marker: next,
        hud: {
          x: p.x,
          y: p.y + 30,
          text: part === 'end' ? secs(next.duration ?? 0) : `${fmt(to)}   ${fmtDelta(to - at)}`,
        },
      });
    },
    end: () => void edit.commit().then(fx.clear),
    cancel() {
      edit.cancel();
      fx.clear();
    },
  };
}

/** Drags the in or out point. */
export function rangeGesture(tl: Tl, which: 'inPoint' | 'outPoint'): Gesture {
  const from = ui[which];
  const snap = snapping(snapPoints(new Set()).filter((s) => s.label !== (which === 'inPoint' ? 'In' : 'Out')));
  const fx = useFx(tl);
  return {
    cursor: 'ew-resize',
    move(p) {
      const t = Math.max(0, timeAt(p.x));
      const s = snap([t], p);
      let to = Math.round(s.at ? s.at.t : onFrame(t));
      const other = which === 'inPoint' ? ui.outPoint : ui.inPoint;
      if (other !== null) to = which === 'inPoint' ? Math.min(to, other) : Math.max(to, other);
      setUi(which, to);
      fx.set({
        guide: s.at,
        hud: { x: p.x, y: p.y + 30, text: `${which === 'inPoint' ? tr('In') : tr('Out')}  ${fmt(to)}` },
      });
    },
    end: fx.clear,
    cancel() {
      setUi(which, from);
      fx.clear();
    },
  };
}

/** Moves the view with the pointer. */
export function panGesture(tl: Tl, p0: Point): Gesture {
  const [x, y] = [ui.scrollX, ui.scrollY];
  return {
    cursor: 'grabbing',
    scroll: 'none',
    move: (p) => tl.setScroll(x + p0.x - p.x, y + p0.y - p.y),
    end: () => undefined,
    cancel: () => tl.setScroll(x, y),
  };
}
