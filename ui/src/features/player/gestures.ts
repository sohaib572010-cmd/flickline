// Moving, scaling and turning pictures on the canvas as live edits.
import { arrangeCopies } from '../../core/copies';
import { settled } from '../../core/actions';
import { toPosition } from '../../core/arrange';
import type { Command, Vec2 } from '../../core/ipc/model';
import { beginLive, liveObject, mergeSteps, type LiveStep } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { animStep, propStep, shownV } from '../../core/props';
import { boundsOf, canvasH, canvasW, sceneAt, toLocal, type SceneLayer } from '../../core/scene';
import { pause } from '../../core/actions';
import { playhead, playing } from '../../core/store/playback';
import { select, ui } from '../../core/store/ui';
import type { TextStyle } from '../../core/ipc/model';
import {
  dragCorner,
  dragEdge,
  factor,
  minFactor,
  rotateAround,
  scaleAround,
  snapAngle,
  startOf,
  turned,
  type Placed,
  type Start,
} from './gizmoMath';
import { candidates, snapBox, type Held } from './guides';
import { t } from '../../core/i18n';
import { clearGesture, setGhosts, setGuides, setHud, toCanvas, zoomOf, type StageCtx } from './stage';

const POS = 'kind.visual.position';
const SCALE = 'kind.visual.scale';
const ROT = 'kind.visual.rotation';
export const WRAP = 'kind.style.wrapWidth';

/** Snapping reach and the way out of it, screen pixels. */
const REACH = 6;
const LEAVE = 9;

const round = (v: number, d = 1e5): number => Math.round(v * d) / d;
const roundV = (v: Vec2): Vec2 => ({ x: round(v.x), y: round(v.y) });

function hudAt(ctx: StageCtx, e: PointerEvent, text: string): void {
  const r = ctx.host().getBoundingClientRect();
  setHud({ x: e.clientX - r.left + 16, y: e.clientY - r.top + 18, text });
}

/** Moves `layers`; `copy` leaves them in place and moves duplicates. */
export function startMove(
  e: PointerEvent,
  ctx: StageCtx,
  layers: SceneLayer[],
  copy: boolean,
  onClick?: () => void,
): void {
  const free = layers.filter((l) => !l.locked);
  const at = playhead();
  const from = toCanvas(ctx, e);
  const x0 = e.clientX;
  const y0 = e.clientY;
  let edit: ReturnType<typeof beginLive> | null = null;
  let held: Held = { x: null, y: null };
  const box = boundsOf(free);
  const ids = new Set(free.map((l) => l.clip.id));
  const copies = copy ? arrangeCopies(free.map((l) => l.clip)) : null;
  let cands: ReturnType<typeof candidates> | null = null;

  const move = (ev: PointerEvent): void => {
    if (edit?.closed || !free.length) return;
    if (!edit) {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < 3) return;
      if (playing()) pause();
      edit = beginLive(copy ? t('Duplicate') : t('Move'), { onEnd: clearGesture });
      const others = sceneAt(at).filter((l) => copy || !ids.has(l.clip.id));
      cands = candidates(
        others.map((l) => boundsOf([l])),
        canvasW(),
        canvasH(),
        { thirds: ui.gridOverlay, safe: ui.safeZones },
      );
    }
    const p = toCanvas(ctx, ev);
    let dx = p.x - from.x;
    let dy = p.y - from.y;
    if (ev.shiftKey) {
      if (Math.abs(dx) >= Math.abs(dy)) dy = 0;
      else dx = 0;
    }
    const k = Math.max(1e-6, zoomOf(ctx.view()));
    if (cands && !ev.ctrlKey && ui.snapping) {
      const b = { x0: box.x0 + dx, x1: box.x1 + dx, y0: box.y0 + dy, y1: box.y1 + dy };
      const s = snapBox(b, cands, REACH / k, LEAVE / k, held);
      held = s.held;
      if (!ev.shiftKey || dx !== 0) dx += s.dx;
      if (!ev.shiftKey || dy !== 0) dy += s.dy;
      setGuides(s.lines.filter((l) => !ev.shiftKey || (l.axis === 'x' ? dx !== 0 : dy !== 0)));
    } else {
      held = { x: null, y: null };
      setGuides([]);
    }
    const lead = free[0];
    if (lead)
      hudAt(ctx, ev, `X ${Math.round(lead.cx + dx - canvasW() / 2)}  Y ${Math.round(lead.cy + dy - canvasH() / 2)}`);
    if (copies) {
      setGhosts(free.map((l) => ({ ...l, cx: l.cx + dx, cy: l.cy + dy })));
      edit.update(copies.commands({ x: (2 * dx) / canvasW(), y: (2 * dy) / canvasH() }));
      return;
    }
    const s = mergeSteps(...free.map((l) => animStep(l.clip, POS, roundV(toPosition(l.cx + dx, l.cy + dy)), at)));
    edit.update(s.commands, { overrides: s.overrides ?? {} });
  };
  dragPointer(ctx.host(), e, {
    move,
    up: () => {
      if (!edit) return onClick?.();
      const ghost = copies && !edit.closed;
      void edit.commit();
      if (ghost) void settled().then(() => select(copies.ids));
    },
    cancel: () => edit?.cancel(),
  });
}

/** Position, scale and rotation of every clip, only what changed. */
function placedStep(l: SceneLayer, s: Start, p: Placed, at: number): LiveStep {
  const steps: LiveStep[] = [];
  if (Math.abs(p.cx - s.cx) > 1e-3 || Math.abs(p.cy - s.cy) > 1e-3)
    steps.push(animStep(l.clip, POS, roundV(toPosition(p.cx, p.cy)), at));
  if (Math.abs(p.scale.x - s.scale.x) > 1e-7 || Math.abs(p.scale.y - s.scale.y) > 1e-7)
    steps.push(animStep(l.clip, SCALE, roundV(p.scale), at));
  if (Math.abs(p.rot - s.rot) > 1e-6) steps.push(animStep(l.clip, ROT, round(p.rot, 100), at));
  return mergeSteps(...steps);
}

/** Drags a handle of the selection. */
export function startHandle(
  e: PointerEvent,
  ctx: StageCtx,
  layers: SceneLayer[],
  mode: 'corner' | 'edge' | 'rotate',
  sx: number,
  sy: number,
): void {
  if (e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  const free = layers.filter((l) => !l.locked);
  const one = free.length === 1 ? free[0] : undefined;
  if (!free.length) return;
  const at = playhead();
  const starts = free.map((l) => startOf(l, shownV(l.clip, SCALE)));
  const b = boundsOf(free);
  const center = one ? { x: one.cx, y: one.cy } : { x: (b.x0 + b.x1) / 2, y: (b.y0 + b.y1) / 2 };
  const opposite = { x: sx < 0 ? b.x1 : b.x0, y: sy < 0 ? b.y1 : b.y0 };
  const from = toCanvas(ctx, e);
  const text = one?.clip.kind.type === 'text' || one?.clip.kind.type === 'caption';
  const wrap = mode === 'edge' && text;
  const edit = beginLive(mode === 'rotate' ? t('Rotate') : wrap ? t('Text width') : t('Scale'), {
    onEnd: clearGesture,
  });

  const move = (ev: PointerEvent): void => {
    if (edit.closed) return;
    const p = toCanvas(ctx, ev);
    if (wrap && one) {
      const q = toLocal(one, p);
      const s = Math.abs(shownV(one.clip, SCALE).x) || 1;
      const w = Math.max(0.03, Math.min(4, (2 * Math.abs(q.x)) / s / canvasW()));
      const step = propStep(one.clip, WRAP, round(w, 1e4));
      edit.update(step.commands, { overrides: step.overrides ?? {} });
      return hudAt(ctx, ev, t('Width {width}%', { width: Math.round(w * 100) }));
    }
    let placed: Placed[];
    if (mode === 'rotate') {
      const d = turned(center, from, p);
      const first = starts[0]?.rot ?? 0;
      const base = one ? first : 0;
      const to = snapAngle(base + d, ev.shiftKey ? 'step' : ev.ctrlKey ? 'free' : 'snap');
      placed = starts.map((s) => rotateAround(s, center, to - base));
      hudAt(ctx, ev, `${Math.round(to * 10) / 10}°`);
    } else if (one && starts[0]) {
      const f = mode === 'corner' ? dragCorner : dragEdge;
      placed = [f(starts[0], sx, sy, from, p, ev.shiftKey)];
    } else {
      const anchor = ev.shiftKey ? opposite : center;
      const k = Math.max(...starts.map(minFactor), factor(anchor, from, p));
      placed = starts.map((s) => scaleAround(s, anchor, k));
    }
    const steps = free.map((l, i) => {
      const s = starts[i];
      const q = placed[i];
      return s && q ? placedStep(l, s, q, at) : { commands: [] as Command[] };
    });
    if (mode === 'edge' && one) steps.push(propStep(one.clip, 'kind.visual.uniformScale', false));
    const s = mergeSteps(...steps);
    edit.update(s.commands, { overrides: s.overrides ?? {} });
    if (mode !== 'rotate') {
      const s0 = starts[0];
      const q = placed[0];
      if (s0 && q) {
        const kx = q.scale.x / (s0.scale.x || 1);
        const ky = q.scale.y / (s0.scale.y || 1);
        const pct = Math.round(Math.abs(q.scale.x) * 100);
        hudAt(ctx, ev, one ? `${Math.round(s0.w * kx)}×${Math.round(s0.h * ky)}  ${pct}%` : `${Math.round(kx * 100)}%`);
      }
    }
  };
  dragPointer(e.currentTarget as Element, e, {
    move,
    up: () => void edit.commit(),
    cancel: () => edit.cancel(),
  });
}

/** Width of the wrap box at scale 1, or `null` when lines never wrap. */
export function wrapBox(l: SceneLayer): number | null {
  const k = l.clip.kind;
  if (k.type !== 'text' && k.type !== 'caption') return null;
  const st = liveObject<TextStyle>(l.clip, 'kind.style');
  if (st.orientation === 'stacked') return null;
  const w = st.wrapWidth ?? (k.type === 'caption' ? 0.9 : null);
  return w === null ? null : w * canvasW();
}
