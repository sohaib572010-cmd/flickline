// Things dragged from the panels over the timeline: what a drop would do is
// shown on the tracks themselves, exactly as it would be stored.
import * as A from '../../core/actions';
import type { DragPayload, DragPoint, DropZone } from '../../core/dnd';
import {
  insertionOf,
  lookCommand,
  nearestCut,
  placeCommands,
  trackKindOf,
  transitionCommand,
  type Insertion,
} from '../../core/insert';
import type { Command, TrackTarget } from '../../core/ipc/model';
import { beginLive, type LiveEdit } from '../../core/live';
import { playhead } from '../../core/store/playback';
import { project, type ClipState } from '../../core/store/project';
import { select, setUi, toast, ui } from '../../core/store/ui';
import { HEADER_W, hitTest, trackHeight } from './geometry';
import { laneAt, modeOf } from './gestures/move';
import { pointOf, useFx } from './gestures/run';
import { t, t as tr } from '../../core/i18n';
import { fmt, onFrame, px, snapPoints, snapping, timeAt, type Ghost, type Tl } from './view';

interface Plan {
  commands: Command[];
  /** Selects what was added. */
  done: () => void;
  /** Instead of commands: a sound that is not in the project yet. */
  sound?: () => void;
}

export function timelineZone(tl: Tl): DropZone {
  const fx = useFx(tl);
  let held: { p: DragPayload; ins: Insertion | null; snap: ReturnType<typeof snapping> } | null = null;
  let edit: LiveEdit | null = null;

  const stop = (): void => {
    edit?.cancel();
    edit = null;
    held = null;
    fx.clear();
  };

  const plan = (p: DragPayload, e: DragPoint): Plan | null => {
    const at = pointOf(tl, e as PointerEvent);
    if (at.x < HEADER_W) return null;
    if (held?.p !== p) held = { p, ins: insertionOf(p), snap: snapping(snapPoints(new Set())) };
    const { ins, snap } = held;
    const live = (commands: Command[], previewTime?: number): void => {
      if (!edit || edit.closed)
        edit = beginLive(ins?.label ?? tr('Add {kind}', { kind: tr(p.kind) }), { kind: 'preview' });
      edit.update(commands, { layout: true, ...(previewTime === undefined ? {} : { previewTime }) });
    };
    const hit = hitTest(at.x, at.y, tl.rows(), tl.shown().clips, ui.pxPerSec, ui.scrollX);
    const under = hit.kind === 'clip' ? project.clips[hit.clipId] : undefined;

    if (p.kind === 'transition') {
      const row = hit.kind === 'clip' || hit.kind === 'track' ? tl.row(hit.trackId) : undefined;
      const cut = nearestCut(timeAt(at.x), row?.kind === 'video' ? row.id : undefined);
      if (!cut) return null;
      const commands = [transitionCommand(p.id, cut)];
      live(commands, cut.time);
      fx.set({ cut: { t: cut.time, row: cut.track }, target: cut.left.id });
      return {
        commands,
        done: () => setUi({ selection: [], selectedTransition: cut.left.id, inspectorTab: 'transition' }),
      };
    }

    const look = under && !project.tracks[under.trackId]?.locked ? lookCommand(p, under) : null;
    if (look && under) {
      const now = playhead();
      const inside = now >= under.start && now < under.start + under.duration;
      live([look], inside ? now : under.start + Math.round(under.duration / 2));
      fx.set({ target: under.id });
      return { commands: [look], done: () => select([under.id]) };
    }
    if (!ins) return null;

    const first = ins.clips[0]?.clip;
    const kind = first ? trackKindOf(first) : 'audio';
    const end = ins.sound?.duration ?? Math.max(0, ...ins.clips.map((c) => c.at + c.clip.duration));
    const raw = Math.max(0, timeAt(at.x));
    const s = snap([raw, raw + end], at);
    const t = Math.max(0, Math.round(s.at ? raw + s.delta : onFrame(raw)));
    const lane = laneAt(tl.rows(), at.y, kind);
    const target: TrackTarget = lane?.row?.isMain ? { type: 'main' } : (lane?.target ?? { type: 'auto' });
    const commands = ins.sound ? [] : placeCommands(ins, t, target, modeOf(at));
    if (commands.length) live(commands);
    // On a track of its own there is nothing to look at yet but the item itself.
    const h = lane?.row?.h ?? trackHeight(kind, false);
    const y = lane?.row?.y ?? at.y - h / 2;
    const box = (clip: ClipState, d: number): Ghost => ({ clip, start: t + d, duration: clip.duration, y, h });
    const ghosts = ins.sound
      ? [box(soundBox(ins.sound), 0)]
      : lane?.row
        ? []
        : ins.clips.filter((c) => trackKindOf(c.clip) === kind).map((c) => box({ ...c.clip, trackId: '' }, c.at));
    fx.set({
      held: new Set(ins.clips.map((c) => c.clip.id)),
      ghosts,
      guide: s.at,
      insertY: lane?.insertY ?? null,
      hud: { x: at.x, y: at.y, text: `${fmt(t)}${px(end) < 60 ? `   ${ins.label}` : ''}` },
    });
    const { sound } = ins;
    return {
      commands,
      done: () => select(ins.clips.map((c) => c.clip.id).filter((id) => project.clips[id])),
      ...(sound ? { sound: () => void A.addSfx(sound.file, target, t) } : {}),
    };
  };

  return {
    get el() {
      return tl.el;
    },
    over(p, e) {
      const ok = plan(p, e);
      if (!ok) {
        edit?.cancel();
        edit = null;
        fx.clear();
      }
      return ok !== null;
    },
    leave: stop,
    drop(p, e) {
      const what = plan(p, e);
      const mine = edit;
      edit = null;
      held = null;
      setUi('focus', 'timeline');
      if (!what) {
        mine?.cancel();
        fx.clear();
        if (p.kind === 'transition') toast(t('Transitions go between two clips that touch'));
      } else if (what.sound) {
        fx.clear();
        what.sound();
      } else if (mine)
        void mine.commit(what.commands).then((ok) => {
          fx.clear();
          if (ok) what.done();
        });
    },
  };
}

const soundBox = (s: { name: string; duration: number }): ClipState =>
  ({
    id: 'sound',
    name: s.name,
    start: 0,
    duration: s.duration,
    enabled: true,
    kind: {
      type: 'media',
      media: '',
      audioOnly: true,
      audio: { fadeIn: 0, fadeOut: 0, muted: false, beats: [], volumeDb: { base: 0 } },
      speed: { type: 'constant', rate: 1, preservePitch: true },
      effects: [],
      animation: { in: null, out: null, combo: null, loop: null },
      filter: null,
      freeze: null,
      reversed: false,
    },
    transitionOut: null,
    link: null,
    attachedTo: null,
    trackId: '',
  }) as unknown as ClipState;
