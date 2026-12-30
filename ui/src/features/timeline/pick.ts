// What is under the pointer: the cursor it gets, what a press does there and
// what a double click opens. Hovering and pressing ask the same question, so
// the cursor never promises something else.
import { openText, isTextClip } from '../../core/textSession';
import { run, seek } from '../../core/actions';
import type { Command } from '../../core/ipc/model';
import { animatedProps } from '../../core/props';
import { openCompound } from '../../core/scope';
import { project, type ClipState } from '../../core/store/project';
import { select, setUi, ui, type KeyRef } from '../../core/store/ui';
import { editMarker } from './MarkerDialog';
import { HEADER_W, LANE_H, RULER_H, hitTest, rowH, volumeLineY, type LayoutTrack } from './geometry';
import { evalF } from '../../core/props';
import { fadeGesture, volumeGesture, volumeKeyAt, volumeOf } from './gestures/audio';
import {
  neighbour,
  rollGesture,
  slideGesture,
  slipGesture,
  transitionGesture,
  trimGesture,
  type Edge,
} from './gestures/edges';
import { keyframeGesture, keysAt, keysOf, pickKeys } from './gestures/keyframes';
import { marqueeGesture } from './gestures/marquee';
import { moveGesture } from './gestures/move';
import { markerGesture, panGesture, rangeGesture, scrubGesture } from './gestures/ruler';
import { press } from './gestures/run';
import { FADE_Y, KEY_Y, fadeHandles, transitionHalf } from './render';
import { onFrame, px, snapPoints, snapping, timeAt, xOf, type Gesture, type Point, type Tl } from './view';

export interface Pick {
  cursor: string;
  press?: () => Gesture | null;
  open?: () => void;
  volume?: string;
  razor?: { t: number; row: LayoutTrack | null };
  /** For the context menu. */
  clip?: string;
  track?: string;
  marker?: string;
  keys?: KeyRef[];
  tip?: string;
}

const locked = (c: ClipState): boolean => !!project.tracks[c.trackId]?.locked;

/** The clip whose selection Shift+click extends from. */
let anchor: string | null = null;

function clickSelect(c: ClipState, p: Point): (() => void) | undefined {
  if (p.shift && !p.ctrl) {
    const a = anchor ? project.clips[anchor] : undefined;
    const list = project.tracks[c.trackId]?.clipIds ?? [];
    if (a?.trackId === c.trackId) {
      const [i, j] = [list.indexOf(a.id), list.indexOf(c.id)].sort((x, y) => x - y);
      select([...new Set([...ui.selection, ...list.slice(i, (j ?? 0) + 1)])]);
    } else if (!ui.selection.includes(c.id)) select([...ui.selection, c.id]);
    return undefined;
  }
  anchor = c.id;
  if (p.ctrl) {
    // Deselected on release only, so that a selected clip can still be dragged.
    if (ui.selection.includes(c.id)) return () => select(ui.selection.filter((id) => id !== c.id));
    select([...ui.selection, c.id]);
    return undefined;
  }
  if (!ui.selection.includes(c.id)) {
    select([c.id]);
    return undefined;
  }
  return ui.selection.length > 1 ? () => select([c.id]) : undefined;
}

let razorSnap: { key: string; snap: ReturnType<typeof snapping> } | null = null;
/** Where the razor cuts: on a frame, or at a snap target. */
function razorTime(p: Point): number {
  const key = `${project.id}${project.version}|${ui.selection.length}`;
  if (razorSnap?.key !== key) razorSnap = { key, snap: snapping(snapPoints(new Set())) };
  const t = Math.max(0, timeAt(p.x));
  const s = razorSnap.snap([t], p);
  return Math.round(s.at ? s.at.t : onFrame(t));
}

function pickRuler(tl: Tl, p: Point): Pick {
  for (const m of [...project.markers].reverse()) {
    const x = xOf(m.time);
    const end = m.duration ? xOf(m.time + m.duration) : null;
    const open = (): void => editMarker(m.id);
    if (p.y >= RULER_H - 15 && p.x >= x - 3 && p.x <= x + 9)
      return {
        cursor: 'pointer',
        marker: m.id,
        open,
        tip: [m.label, m.note].filter(Boolean).join('\n'),
        press: () => press(p, { click: () => seek(m.time), drag: () => markerGesture(tl, p, m, 'start') }),
      };
    if (end !== null && p.y >= RULER_H - 15 && Math.abs(p.x - end) <= 4)
      return { cursor: 'ew-resize', marker: m.id, open, press: () => markerGesture(tl, p, m, 'end') };
  }
  for (const which of ['inPoint', 'outPoint'] as const) {
    const t = ui[which];
    if (t !== null && p.y >= RULER_H - 8 && Math.abs(p.x - xOf(t)) <= 5)
      return { cursor: 'ew-resize', press: () => rangeGesture(tl, which) };
  }
  return { cursor: 'default', press: () => scrubGesture(p, tl) };
}

/** Transition chips, the volume line, fades and keyframes on a clip. */
function pickOnClip(tl: Tl, p: Point, row: LayoutTrack, c: ClipState): Pick | null {
  const x0 = xOf(c.start);
  const w = px(c.duration);
  const base = { clip: c.id, track: row.id };
  const selected = ui.selection.includes(c.id);
  if (Math.abs(p.y - (row.y + row.h - KEY_Y)) <= 6 && w > 10) {
    const t = animatedProps(c)
      .flatMap((a) => keysOf(c, a.path).map((k) => k.t))
      .find((k) => Math.abs(p.x - (x0 + px(k))) <= 5);
    if (t !== undefined && selected) {
      const refs = keysAt(c, t);
      return {
        ...base,
        cursor: 'pointer',
        keys: refs,
        press: () => {
          pickKeys(refs, p);
          return press(p, { click: () => seek(c.start + t), drag: () => keyframeGesture(tl, p, c.start + t) });
        },
      };
    }
  }
  if (c.kind.type !== 'media' || c.kind.audio.muted || !project.media[c.kind.media]?.info.hasAudio) return null;
  const audio = row.kind === 'audio' || c.kind.audioOnly;
  if (!audio && row.h < 44) return null;
  if (audio && selected && w >= 40) {
    const [a, b] = fadeHandles(x0, w, px(c.kind.audio.fadeIn), px(c.kind.audio.fadeOut));
    const side =
      Math.hypot(p.x - a, p.y - row.y - FADE_Y) <= 7
        ? 'in'
        : Math.hypot(p.x - b, p.y - row.y - FADE_Y) <= 7
          ? 'out'
          : null;
    if (side) return { ...base, cursor: 'ew-resize', press: () => fadeGesture(tl, c, side) };
  }
  if (w < 12) return null;
  const lineY = (db: number): number => volumeLineY(row, db);
  const key = volumeKeyAt(c, p, lineY);
  const vol = volumeOf(c);
  if (!vol) return null;
  if (key < 0 && Math.abs(p.y - lineY(evalF(vol, timeAt(p.x) - c.start))) > 5) return null;
  return {
    ...base,
    cursor: key >= 0 ? 'move' : p.ctrl ? 'copy' : 'ns-resize',
    volume: c.id,
    open: () => {
      const cmd: Command =
        key >= 0
          ? {
              type: 'removeKeyframe',
              clip: c.id,
              path: 'kind.audio.volumeDb',
              keyframe: vol.keyframes?.[key]?.id ?? '',
            }
          : { type: 'setClipProps', id: c.id, patch: { kind: { audio: { volumeDb: { base: 0, keyframes: null } } } } };
      void run(cmd);
    },
    press: () => {
      if (!selected) select([c.id]);
      return key < 0 && p.ctrl
        ? volumeGesture(tl, p, c, { add: true })
        : press(p, { drag: () => volumeGesture(tl, p, c, { key }) });
    },
  };
}

function openClip(c: ClipState): void {
  const { kind, id } = c;
  if (kind.type === 'compound') void openCompound(id);
  else if (isTextClip(c)) openText(id, { canvas: true, at: 'all' });
  else if (kind.type === 'media' && project.media[kind.media]) setUi('sourcePreviewId', kind.media);
}

function pickLane(tl: Tl, p: Point, row: LayoutTrack): Pick {
  const i = Math.floor((p.y - row.y - row.h) / LANE_H);
  const t = timeAt(p.x);
  const slop = 6;
  for (const c of tl.shown().clips(row.id)) {
    if (!ui.expanded.includes(c.id) || xOf(c.start) - slop > p.x || xOf(c.start + c.duration) + slop < p.x) continue;
    const prop = animatedProps(c)[i];
    if (!prop) continue;
    const key = keysOf(c, prop.path).find((k) => Math.abs(xOf(c.start + k.t) - p.x) <= slop);
    if (!key) return { cursor: 'default', clip: c.id, track: row.id, press: () => marqueeKeys(tl, p, c, row) };
    const refs = [{ clip: c.id, path: prop.path, id: key.id }];
    return {
      cursor: locked(c) ? 'not-allowed' : 'pointer',
      clip: c.id,
      track: row.id,
      keys: refs,
      press: () => {
        if (locked(c)) return null;
        pickKeys(refs, p);
        return press(p, { click: () => seek(c.start + key.t), drag: () => keyframeGesture(tl, p, c.start + key.t) });
      },
    };
  }
  return {
    cursor: 'default',
    track: row.id,
    press: () => press(p, { click: () => seek(t), drag: () => marqueeGesture(tl, p) }),
  };
}

/** Selects the keyframes of a clip's lanes inside a box. */
function marqueeKeys(tl: Tl, p0: Point, c: ClipState, row: LayoutTrack): Gesture {
  const before = ui.selectedKeys;
  return {
    move(p) {
      const [xa, xb] = [Math.min(p0.x, p.x), Math.max(p0.x, p.x)];
      const [ya, yb] = [Math.min(p0.y, p.y), Math.max(p0.y, p.y)];
      const hit = animatedProps(c).flatMap((a, i): KeyRef[] => {
        const y = row.y + row.h + (i + 0.5) * LANE_H;
        if (y < ya || y > yb) return [];
        return keysOf(c, a.path)
          .filter((k) => xOf(c.start + k.t) >= xa && xOf(c.start + k.t) <= xb)
          .map((k) => ({ clip: c.id, path: a.path, id: k.id }));
      });
      setUi('selectedKeys', p.shift || p.ctrl ? [...before, ...hit] : hit);
      tl.fx = { marquee: { x0: p0.x, y0: p0.y, x1: p.x, y1: p.y } };
      tl.paint();
    },
    end(p) {
      if (Math.hypot(p.x - p0.x, p.y - p0.y) < 4) setUi('selectedKeys', []);
      tl.fx = {};
      tl.paint();
    },
    cancel() {
      setUi('selectedKeys', before);
      tl.fx = {};
      tl.paint();
    },
  };
}

export function pick(tl: Tl, p: Point): Pick {
  if (p.x < HEADER_W) return { cursor: 'default' };
  if (ui.tool === 'hand') return { cursor: 'grab', press: () => panGesture(tl, p) };
  if (p.y < RULER_H) return pickRuler(tl, p);
  const rows = tl.rows();
  const row = rows.find((r) => p.y >= r.y && p.y < r.y + rowH(r));
  const t = timeAt(p.x);

  if (ui.tool === 'split') {
    const at = razorTime(p);
    const hit = hitTest(p.x, p.y, rows, tl.shown().clips, ui.pxPerSec, ui.scrollX);
    const c = hit.kind === 'clip' ? project.clips[hit.clipId] : undefined;
    if (!p.shift && (!c || locked(c)))
      return { cursor: c ? 'not-allowed' : 'default', ...(row ? { track: row.id } : {}) };
    return {
      cursor: 'crosshair',
      ...(c ? { clip: c.id } : {}),
      razor: { t: at, row: p.shift ? null : (row ?? null) },
      press: () => {
        void run({
          type: 'split',
          time: at,
          scope: p.shift || !c ? { type: 'allTracks' } : { type: 'clips', ids: [c.id] },
          unlinked: p.alt,
        });
        return null;
      },
    };
  }

  if (row && p.y >= row.y + row.h) return pickLane(tl, p, row);

  // Transitions lie over the clips they join.
  if (row && Math.abs(p.y - (row.y + row.h / 2)) <= 9) {
    for (const a of tl.shown().clips(row.id)) {
      if (!a.transitionOut) continue;
      const half = transitionHalf(a.transitionOut.duration, ui.pxPerSec);
      const dx = Math.abs(p.x - xOf(a.start + a.duration));
      if (dx > half) continue;
      const edge = dx > half - 6;
      const c = project.clips[a.id];
      if (!c) break;
      return {
        cursor: locked(c) ? 'not-allowed' : edge ? 'ew-resize' : 'pointer',
        track: row.id,
        press: () => {
          setUi({ selectedTransition: c.id, selection: [], selectedKeys: [], inspectorTab: 'transition' });
          return locked(c) ? null : press(p, { drag: () => transitionGesture(tl, p, c) });
        },
      };
    }
  }

  const hit = hitTest(p.x, p.y, rows, tl.shown().clips, ui.pxPerSec, ui.scrollX);
  const c = hit.kind === 'clip' ? project.clips[hit.clipId] : undefined;
  if (hit.kind !== 'clip' || !c || !row) {
    return {
      cursor: 'default',
      ...(row ? { track: row.id } : {}),
      press: () => {
        if (!p.shift && !p.ctrl) {
          select([]);
          anchor = null;
        }
        return press(p, { click: () => seek(t), drag: () => marqueeGesture(tl, p) });
      },
    };
  }
  const at = { clip: c.id, track: row.id, open: () => openClip(c) };
  const click = (after?: () => void) => (): void => {
    after?.();
    if (ui.clickMovesPlayhead && !p.shift && !p.ctrl) seek(t);
  };
  if (locked(c))
    return {
      ...at,
      cursor: 'not-allowed',
      press: () => press(p, { click: click(clickSelect(c, p)), drag: () => null }),
    };

  if (hit.part === 'body' && ui.tool === 'select') {
    const on = pickOnClip(tl, p, row, c);
    if (on) return on;
  }
  // What the edges and the body do depends on the tool.
  if (ui.tool === 'roll' || hit.part !== 'body') {
    const edge: Edge = hit.part !== 'body' ? hit.part : p.x < xOf(c.start) + px(c.duration) / 2 ? 'start' : 'end';
    const other = neighbour(c, edge);
    const roll = ui.tool === 'roll';
    if (!roll && ui.tool !== 'select' && ui.tool !== 'ripple') {
      /* slip and slide work on the whole clip */
    } else if (roll && !other)
      return { ...at, cursor: 'not-allowed', press: () => press(p, { click: click(), drag: () => null }) };
    else
      return {
        ...at,
        cursor: roll ? 'col-resize' : 'ew-resize',
        press: () => {
          const after = clickSelect(c, p);
          return press(p, {
            click: () => after?.(),
            drag: () =>
              roll && other
                ? edge === 'end'
                  ? rollGesture(tl, p, c, other)
                  : rollGesture(tl, p, other, c)
                : trimGesture(tl, p, c, edge, ui.tool === 'ripple'),
          });
        },
      };
  }
  const media = c.kind.type === 'media';
  const slip = ui.tool === 'slip' || (p.ctrl && p.alt);
  return {
    ...at,
    cursor: slip ? (media ? 'ew-resize' : 'not-allowed') : ui.tool === 'slide' ? 'ew-resize' : 'default',
    press: () => {
      const after = slip ? undefined : clickSelect(c, p);
      if (slip) select([c.id]);
      return press(p, {
        click: click(after),
        drag: () =>
          slip
            ? media
              ? slipGesture(tl, p, c)
              : null
            : ui.tool === 'slide'
              ? slideGesture(tl, p, c)
              : moveGesture(tl, p, c),
      });
    },
  };
}
