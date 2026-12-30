// Things dragged from the panels over the picture: they appear where they
// would land, rendered by the engine, before anything is changed.
import * as A from '../../core/actions';
import { toPosition } from '../../core/arrange';
import type { DragPayload, DragPoint, DropZone } from '../../core/dnd';
import {
  insertionOf,
  lookCommand,
  nearestCut,
  placeCommands,
  shifted,
  trackKindOf,
  transitionCommand,
  type Insertion,
} from '../../core/insert';
import type { Clip, Command, Vec2 } from '../../core/ipc/model';
import { beginLive, type LiveEdit } from '../../core/live';
import { boundsOf, canvasH, canvasW, hitLayers, layerOf, sceneAt, type SceneLayer } from '../../core/scene';
import { playhead } from '../../core/store/playback';
import { clipsOf, mainTrack, project } from '../../core/store/project';
import { select, setUi, toast, ui } from '../../core/store/ui';
import { candidates, snapBox, type Candidates, type Held } from './guides';
import { t } from '../../core/i18n';
import { clearGesture, setGhosts, setGuides, toCanvas, zoomOf, type StageCtx } from './stage';

const REACH = 6;
const LEAVE = 9;
/** A picture laid over others starts at half its size. */
const OVERLAY = 0.5;

const smaller = (clip: Clip): Clip => {
  const c = structuredClone(clip);
  if ('visual' in c.kind) {
    const { base } = c.kind.visual.scale;
    c.kind.visual.scale = { ...c.kind.visual.scale, base: { x: base.x * OVERLAY, y: base.y * OVERLAY } };
  }
  return c;
};

const layersOf = (clips: { at: number; clip: Clip }[]): SceneLayer[] =>
  clips.filter((c) => c.at === 0).flatMap((c) => layerOf({ ...c.clip, trackId: '' }) ?? []);

export function playerZone(ctx: StageCtx): DropZone {
  let held: {
    p: DragPayload;
    ins: Insertion | null;
    /** Goes where the pointer is (not onto the main track). */
    free: boolean;
    cands: Candidates;
    snap: Held;
  } | null = null;
  let edit: LiveEdit | null = null;

  const live = (label: string, commands: Command[], previewTime?: number): void => {
    if (!edit || edit.closed) edit = beginLive(label, { kind: 'preview' });
    edit.update(commands, { layout: true, ...(previewTime === undefined ? {} : { previewTime }) });
  };
  const stop = (): void => {
    edit?.cancel();
    edit = null;
    held = null;
    clearGesture();
  };

  const plan = (p: DragPayload, e: DragPoint): { commands: Command[]; done: () => void; sound?: string } | null => {
    if (held?.p !== p) {
      // Dropping onto the picture means the project's picture, not a source preview.
      if (ui.sourcePreviewId) setUi('sourcePreviewId', null);
      if (ui.multicamView) A.toggleMulticamView(false);
      let ins = insertionOf(p);
      const video = !!ins?.clips.some((c) => trackKindOf(c.clip) === 'video');
      const main = mainTrack();
      const free = !!ins && !(video && !(main && clipsOf(main.id).length));
      if (ins && video && free) ins = { ...ins, clips: ins.clips.map((c) => ({ ...c, clip: smaller(c.clip) })) };
      held = {
        p,
        ins,
        free,
        cands: candidates(
          sceneAt(playhead()).map((l) => boundsOf([l])),
          canvasW(),
          canvasH(),
          { thirds: ui.gridOverlay, safe: ui.safeZones },
        ),
        snap: { x: null, y: null },
      };
    }
    const { ins, free } = held;
    const at = playhead();
    const pt = toCanvas(ctx, e);

    if (p.kind === 'transition') {
      const cut = nearestCut(at);
      if (!cut) return null;
      const commands = [transitionCommand(p.id, cut)];
      live(t('Add transition'), commands, cut.time);
      return {
        commands,
        done: () => setUi({ selection: [], selectedTransition: cut.left.id, inspectorTab: 'transition' }),
      };
    }
    if (p.kind === 'effect' || p.kind === 'filter' || p.kind === 'preset') {
      const on = hitLayers(sceneAt(at), pt, 0).find((l) => !l.locked && lookCommand(p, l.clip));
      const look = on && lookCommand(p, on.clip);
      if (on && look) {
        live(t('Add {kind}', { kind: t(p.kind) }), [look]);
        setGhosts([on]);
        return { commands: [look], done: () => select([on.clip.id]) };
      }
      setGhosts(null);
    }
    if (!ins) return null;
    if (ins.sound) return { commands: [], done: () => undefined, sound: ins.sound.file };

    let clips = ins.clips;
    if (free) {
      const box = layersOf(clips);
      let d: Vec2 = { x: pt.x - canvasW() / 2, y: pt.y - canvasH() / 2 };
      if (box.length) {
        const b = boundsOf(box);
        // The pointer holds the middle of what it carries.
        d = { x: pt.x - (b.x0 + b.x1) / 2, y: pt.y - (b.y0 + b.y1) / 2 };
        if (ui.snapping && !e.ctrlKey) {
          const k = Math.max(1e-6, zoomOf(ctx.view()));
          const s = snapBox(
            { x0: b.x0 + d.x, x1: b.x1 + d.x, y0: b.y0 + d.y, y1: b.y1 + d.y },
            held.cands,
            REACH / k,
            LEAVE / k,
            held.snap,
          );
          held.snap = s.held;
          d = { x: d.x + s.dx, y: d.y + s.dy };
          setGuides(s.lines);
        } else setGuides([]);
      }
      const by = toPosition(canvasW() / 2 + d.x, canvasH() / 2 + d.y);
      clips = clips.map((c) => ({ ...c, clip: shifted(c.clip, by) }));
      setGhosts(layersOf(clips));
    }
    const placed = { ...ins, clips };
    const commands = placeCommands(placed, at, free ? { type: 'auto' } : { type: 'main' });
    live(ins.label, commands);
    return { commands, done: () => select(clips.map((c) => c.clip.id).filter((id) => project.clips[id])) };
  };

  return {
    get el() {
      return ctx.host();
    },
    over(p, e) {
      const ok = plan(p, e);
      if (!ok) {
        edit?.cancel();
        edit = null;
        clearGesture();
      }
      // A sound cannot be seen on the picture: its card travels along.
      return ok !== null && !ok.sound;
    },
    leave: stop,
    drop(p, e) {
      const what = plan(p, e);
      const mine = edit;
      edit = null;
      held = null;
      setUi('focus', 'player');
      if (!what) {
        mine?.cancel();
        clearGesture();
        if (p.kind === 'transition') toast(t('Transitions go between two clips that touch'));
      } else if (what.sound) {
        clearGesture();
        void A.addSfx(what.sound);
      } else if (mine)
        void mine.commit(what.commands).then((ok) => {
          clearGesture();
          if (ok) what.done();
        });
    },
  };
}
