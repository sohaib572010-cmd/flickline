// The mask of the selected clip, drawn and dragged in the clip's own space:
// it follows the picture's position, scale and rotation as the renderer does.
import { For, Index, Show, Switch, Match, createEffect, createMemo, createSignal, on, type JSX } from 'solid-js';
import type { Mask, MaskShape, PathPoint, Vec2 } from '../../core/ipc/model';
import { beginLive, liveValue } from '../../core/live';
import { maskIndex, maskPath, maskProps, masksOf, newMask, pen, setPen } from '../../core/masks';
import { patchAll } from '../../core/path';
import { run } from '../../core/actions';
import { dragPointer } from '../../core/pointer';
import { animStep, propStep, setProp, shownF, shownV } from '../../core/props';
import { canvasH, canvasW, rotate, toLocal, visualOf, type SceneLayer } from '../../core/scene';
import { project } from '../../core/store/project';
import { ui } from '../../core/store/ui';
import { playhead, playing } from '../../core/store/playback';
import { turned } from './gizmoMath';
import { t } from '../../core/i18n';
import { selectedLayers, toCanvas, toStage, zoomOf, type StageCtx } from './stage';

export interface MaskGeo {
  shape: MaskShape;
  center: Vec2;
  size: Vec2;
  rot: number;
}

/**
 * Point in mask axes (units: the picture at scale 1) → canvas. The centre is a
 * fraction of the picture, sizes are in units of its short side.
 */
export function maskToCanvas(l: SceneLayer, m: MaskGeo, scale: Vec2, p: Vec2): Vec2 {
  const r = rotate(p.x, p.y, m.rot);
  const x = (r.x + (m.center.x * l.bw) / 2) * scale.x;
  const y = (r.y + (m.center.y * l.bh) / 2) * scale.y;
  const q = rotate(x, y, l.rot);
  return { x: l.cx + q.x, y: l.cy + q.y };
}

/** Canvas point → the picture's axes at scale 1, origin at its centre. */
export function toPicture(l: SceneLayer, scale: Vec2, p: Vec2): Vec2 {
  const q = toLocal(l, p);
  return { x: q.x / (scale.x || 1), y: q.y / (scale.y || 1) };
}

const STAR = Array.from({ length: 10 }, (_, i) => {
  const a = ((-90 + i * 36) * Math.PI) / 180;
  const r = i % 2 ? 0.225 : 0.5;
  return `${(Math.cos(a) * r).toFixed(4)} ${(Math.sin(a) * r).toFixed(4)}`;
}).join('L');

const ZERO: Vec2 = { x: 0, y: 0 };

/** The selected clip as something with a mask; an adjustment covers the canvas. */
function maskLayer(): SceneLayer | null {
  const c = ui.selection.length === 1 ? project.clips[ui.selection[0] ?? ''] : undefined;
  if (!c) return null;
  if (c.kind.type !== 'adjustment') return selectedLayers()[0] ?? null;
  const t = playhead();
  if (t < c.start || t > c.start + c.duration) return null;
  const [w, h] = [canvasW(), canvasH()];
  const locked = !!project.tracks[c.trackId]?.locked;
  return { clip: c, cx: w / 2, cy: h / 2, w, h, rot: 0, bw: w, bh: h, locked };
}

/** SVG path of an outline, in picture units. */
function outline(list: PathPoint[], size: Vec2, short: number, closed = true): string {
  const p = (v: Vec2, t: Vec2 = ZERO): string => `${(v.x + t.x) * size.x * short} ${(v.y + t.y) * size.y * short}`;
  const first = list[0];
  if (!first) return '';
  const side = (a: PathPoint, b: PathPoint): string =>
    `C${p(a.point, a.tangentOut)} ${p(b.point, b.tangentIn)} ${p(b.point)}`;
  let d = `M${p(first.point)}`;
  list.forEach((a, i) => {
    const b = list[i + 1] ?? (closed ? first : null);
    if (b) d += side(a, b);
  });
  return closed ? `${d}Z` : d;
}

function PathPoints(props: {
  layer: SceneLayer;
  geo: MaskGeo;
  short: number;
  at: (x: number, y: number) => Vec2;
  drag: (e: PointerEvent, l: SceneLayer, i: number, part: 'point' | 'tangentIn' | 'tangentOut') => void;
  remove: (l: SceneLayer, i: number) => void;
}): JSX.Element {
  const path = (): PathPoint[] => {
    const m = `${maskPath(maskIndex(props.layer.clip))}.path`;
    return liveValue<PathPoint[]>(props.layer.clip, m) ?? [];
  };
  const pos = (v: Vec2, t: Vec2 = ZERO): Vec2 =>
    props.at((v.x + t.x) * props.geo.size.x * props.short, (v.y + t.y) * props.geo.size.y * props.short);
  return (
    <Index each={path()}>
      {(p, i) => (
        <>
          <For each={['tangentIn', 'tangentOut'] as const}>
            {(part) => (
              <Show when={p()[part].x || p()[part].y}>
                <line
                  class="mask-tangent"
                  x1={pos(p().point).x}
                  y1={pos(p().point).y}
                  x2={pos(p().point, p()[part]).x}
                  y2={pos(p().point, p()[part]).y}
                />
                <circle
                  class="mask-handle tangent"
                  cx={pos(p().point, p()[part]).x}
                  cy={pos(p().point, p()[part]).y}
                  r={4}
                  onPointerDown={(e) => props.drag(e, props.layer, i, part)}
                />
              </Show>
            )}
          </For>
          <rect
            class="mask-handle point"
            data-handle="mask-point"
            x={pos(p().point).x - 4}
            y={pos(p().point).y - 4}
            width={8}
            height={8}
            onPointerDown={(e) => props.drag(e, props.layer, i, 'point')}
            onDblClick={(e) => {
              e.stopPropagation();
              props.remove(props.layer, i);
            }}
          />
        </>
      )}
    </Index>
  );
}

/** Drawing a mask: click for corners, drag for curves, close on the first point. */
function PenLayer(props: { ctx: StageCtx }): JSX.Element {
  const [list, setList] = createSignal<PathPoint[]>([]);
  const [tip, setTip] = createSignal<Vec2 | null>(null);
  createEffect(on(pen, () => setList([])));
  const layer = (): SceneLayer | null => {
    const l = pen() ? maskLayer() : null;
    return l?.clip.id === pen() ? l : null;
  };
  const scale = (l: SceneLayer): Vec2 => (visualOf(l.clip) ? shownV(l.clip, 'kind.visual.scale') : { x: 1, y: 1 });
  const unit = (l: SceneLayer, e: PointerEvent): Vec2 => {
    const p = toPicture(l, scale(l), toCanvas(props.ctx, e));
    const s = Math.min(l.bw, l.bh);
    return { x: p.x / s, y: p.y / s };
  };
  const finish = (): void => {
    const l = layer();
    const pts = list();
    setPen(null);
    if (!l || pts.length < 3) return;
    // Its handles belong around the middle of what was drawn.
    const xs = pts.map((p) => p.point.x);
    const ys = pts.map((p) => p.point.y);
    const mid = { x: (Math.min(...xs) + Math.max(...xs)) / 2, y: (Math.min(...ys) + Math.max(...ys)) / 2 };
    const short = Math.min(l.bw, l.bh);
    const mask: Mask = {
      ...newMask('path'),
      center: { base: { x: (mid.x * short * 2) / l.bw, y: (mid.y * short * 2) / l.bh } },
      path: pts.map((p) => ({ ...p, point: { x: p.point.x - mid.x, y: p.point.y - mid.y } })),
    };
    const all = masksOf(l.clip);
    const next = all.length ? all.map((m, i) => (i === maskIndex(l.clip) ? mask : m)) : [mask];
    void run({ type: 'setClipProps', id: l.clip.id, patch: patchAll(maskProps(l.clip, next)) }, true);
  };
  const press = (e: PointerEvent): void => {
    const l = layer();
    if (!l || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const q = unit(l, e);
    const first = list()[0];
    const near = 10 / Math.max(1e-6, zoomOf(props.ctx.view()) * Math.abs(scale(l).x) * Math.min(l.bw, l.bh));
    if (first && list().length > 2 && Math.hypot(first.point.x - q.x, first.point.y - q.y) < near) return finish();
    const n = list().length;
    setList([...list(), { point: q, tangentIn: ZERO, tangentOut: ZERO }]);
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        const p = unit(l, ev);
        const t = { x: p.x - q.x, y: p.y - q.y };
        setList(list().map((x, i) => (i === n ? { point: q, tangentOut: t, tangentIn: { x: -t.x, y: -t.y } } : x)));
      },
      up: () => undefined,
      cancel: () => setPen(null),
    });
  };
  return (
    <Show when={layer()}>
      {(l) => {
        const s = (): Vec2 => scale(l());
        const short = (): number => Math.min(l().bw, l().bh);
        const matrix = (): string => {
          const p = toStage(props.ctx.view(), { x: l().cx, y: l().cy });
          const k = zoomOf(props.ctx.view());
          return `translate(${p.x} ${p.y}) rotate(${l().rot}) scale(${k * s().x} ${k * s().y})`;
        };
        const at = (v: Vec2): Vec2 =>
          toStage(
            props.ctx.view(),
            maskToCanvas(l(), { shape: 'path', center: ZERO, size: { x: 1, y: 1 }, rot: 0 }, s(), {
              x: v.x * short(),
              y: v.y * short(),
            }),
          );
        const shown = (): PathPoint[] => {
          const t = tip();
          return t && list().length ? [...list(), { point: t, tangentIn: ZERO, tangentOut: ZERO }] : list();
        };
        return (
          <g class="pen">
            <rect
              class="pen-area"
              width={props.ctx.view().w}
              height={props.ctx.view().h}
              onPointerDown={press}
              onPointerMove={(e) => setTip(e.buttons ? null : unit(l(), e))}
              onDblClick={(e) => {
                e.stopPropagation();
                finish();
              }}
            />
            <path
              class="mask-outline drawing"
              transform={matrix()}
              d={outline(shown(), { x: 1, y: 1 }, short(), false)}
            />
            <Index each={list()}>
              {(p, i) => (
                <circle
                  class={`mask-handle ${i ? '' : 'first'}`}
                  cx={at(p().point).x}
                  cy={at(p().point).y}
                  r={i ? 4 : 6}
                  style={{ 'pointer-events': 'none' }}
                />
              )}
            </Index>
          </g>
        );
      }}
    </Show>
  );
}

export function MaskOverlay(props: { ctx: StageCtx }): JSX.Element {
  const layer = createMemo((): SceneLayer | null => {
    if (playing() || pen()) return null;
    const l = maskLayer();
    return l && masksOf(l.clip).length ? l : null;
  });
  /** Dotted path of the edited mask. */
  const M = (l: SceneLayer): string => maskPath(maskIndex(l.clip));
  const maskOf = (l: SceneLayer): Mask | undefined => masksOf(l.clip)[maskIndex(l.clip)];
  const geo = (l: SceneLayer): MaskGeo & { feather: number; round: number } => ({
    shape: maskOf(l)?.shape ?? 'circle',
    center: shownV(l.clip, `${M(l)}.center`),
    size: shownV(l.clip, `${M(l)}.size`),
    rot: shownF(l.clip, `${M(l)}.rotation`),
    feather: shownF(l.clip, `${M(l)}.feather`),
    round: shownF(l.clip, `${M(l)}.roundness`),
  });
  const scaleOf = (l: SceneLayer): Vec2 => (visualOf(l.clip) ? shownV(l.clip, 'kind.visual.scale') : { x: 1, y: 1 });

  const start = (e: PointerEvent, mode: 'center' | 'size' | 'rotate' | 'feather'): void => {
    const l = layer();
    if (!l || l.locked || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const at = playhead();
    const g = geo(l);
    const scale = scaleOf(l);
    const short = Math.min(l.bw, l.bh);
    const pic = (ev: PointerEvent): Vec2 => toPicture(l, scale, toCanvas(props.ctx, ev));
    const p0 = pic(e);
    const c = { x: (g.center.x * l.bw) / 2, y: (g.center.y * l.bh) / 2 };
    const edit = beginLive(t('Mask {mode}', { mode }));
    const show = (path: string, value: number | Vec2): void => {
      const s = animStep(l.clip, `${M(l)}.${path}`, value, at);
      edit.update(s.commands, { overrides: s.overrides ?? {} });
    };
    const move = (ev: PointerEvent): void => {
      if (edit.closed) return;
      const p = pic(ev);
      if (mode === 'center') {
        let x = g.center.x + ((p.x - p0.x) * 2) / l.bw;
        let y = g.center.y + ((p.y - p0.y) * 2) / l.bh;
        if (!ev.ctrlKey) {
          if (Math.abs(x) < 0.02) x = 0;
          if (Math.abs(y) < 0.02) y = 0;
        }
        show('center', { x, y });
      } else if (mode === 'size') {
        const q0 = rotate(p0.x - c.x, p0.y - c.y, -g.rot);
        const q = rotate(p.x - c.x, p.y - c.y, -g.rot);
        const lim = (v: number): number => Math.max(0.02, Math.min(4, v));
        if (ev.shiftKey) {
          const k = Math.hypot(q.x, q.y) / Math.max(1e-3, Math.hypot(q0.x, q0.y));
          show('size', { x: lim(g.size.x * k), y: lim(g.size.y * k) });
        } else
          show('size', {
            x: lim(g.size.x + ((Math.abs(q.x) - Math.abs(q0.x)) * 2) / short),
            y: lim(g.size.y + ((Math.abs(q.y) - Math.abs(q0.y)) * 2) / short),
          });
      } else if (mode === 'rotate') {
        const deg = g.rot + turned(c, p0, p);
        show('rotation', ev.shiftKey ? Math.round(deg / 15) * 15 : Math.round(deg * 10) / 10);
      } else {
        const q0 = rotate(p0.x - c.x, p0.y - c.y, -g.rot);
        const q = rotate(p.x - c.x, p.y - c.y, -g.rot);
        show('feather', Math.max(0, Math.min(100, g.feather + ((q.y - q0.y) / short) * 200)));
      }
    };
    dragPointer(e.currentTarget as Element, e, { move, up: () => void edit.commit(), cancel: () => edit.cancel() });
  };

  const points = (l: SceneLayer): PathPoint[] =>
    liveValue<PathPoint[]>(l.clip, `${M(l)}.path`) ?? maskOf(l)?.path ?? [];
  const setPoints = (l: SceneLayer, list: PathPoint[]): void => void setProp(l.clip, `${M(l)}.path`, list);
  /** Canvas point → outline units. */
  const toOutline = (l: SceneLayer, e: { clientX: number; clientY: number }): Vec2 => {
    const g = geo(l);
    const p = toPicture(l, scaleOf(l), toCanvas(props.ctx, e));
    const q = rotate(p.x - (g.center.x * l.bw) / 2, p.y - (g.center.y * l.bh) / 2, -g.rot);
    const short = Math.min(l.bw, l.bh);
    return { x: q.x / (short * (g.size.x || 1)), y: q.y / (short * (g.size.y || 1)) };
  };
  const dragPoint = (e: PointerEvent, l: SceneLayer, i: number, part: 'point' | 'tangentIn' | 'tangentOut'): void => {
    if (e.button !== 0 || l.locked) return;
    e.preventDefault();
    e.stopPropagation();
    const from = points(l).map((p) => ({ ...p }));
    const p0 = from[i];
    if (!p0) return;
    const q0 = toOutline(l, e);
    const path = `${M(l)}.path`;
    const edit = beginLive(t('Mask outline'));
    // Alt pulls curve handles out of a corner.
    const bend = part === 'point' && e.altKey;
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        const q = toOutline(l, ev);
        const d = { x: q.x - q0.x, y: q.y - q0.y };
        const neg = (v: Vec2): Vec2 => ({ x: -v.x, y: -v.y });
        const add = (v: Vec2): Vec2 => ({ x: v.x + d.x, y: v.y + d.y });
        const next = bend
          ? { ...p0, tangentOut: d, tangentIn: neg(d) }
          : part === 'point'
            ? { ...p0, point: add(p0.point) }
            : part === 'tangentOut'
              ? { ...p0, tangentOut: add(p0.tangentOut), ...(ev.altKey ? {} : { tangentIn: neg(add(p0.tangentOut)) }) }
              : { ...p0, tangentIn: add(p0.tangentIn), ...(ev.altKey ? {} : { tangentOut: neg(add(p0.tangentIn)) }) };
        const s = propStep(
          l.clip,
          path,
          from.map((p, j) => (j === i ? next : p)),
        );
        edit.update(s.commands, { overrides: s.overrides ?? {} });
      },
      up: () => void edit.commit(),
      cancel: () => edit.cancel(),
    });
  };
  const removePoint = (l: SceneLayer, i: number): void => {
    const list = points(l);
    if (list.length > 3)
      setPoints(
        l,
        list.filter((_, j) => j !== i),
      );
  };
  const addPoint = (e: MouseEvent, l: SceneLayer): void => {
    e.stopPropagation();
    if (l.locked) return;
    const q = toOutline(l, e);
    const list = points(l);
    // Into the side whose ends are the closest detour.
    let best = 0;
    let least = Infinity;
    list.forEach((p, i) => {
      const n = list[(i + 1) % list.length] ?? p;
      const d = (a: Vec2): number => Math.hypot(a.x - q.x, a.y - q.y);
      const detour = d(p.point) + d(n.point) - Math.hypot(p.point.x - n.point.x, p.point.y - n.point.y);
      if (detour < least) [least, best] = [detour, i + 1];
    });
    setPoints(l, [...list.slice(0, best), { point: q, tangentIn: ZERO, tangentOut: ZERO }, ...list.slice(best)]);
  };

  return (
    <>
      <PenLayer ctx={props.ctx} />
      <Show when={layer()}>
        {(l) => {
          const g = createMemo(() => geo(l()));
          const s = (): Vec2 => scaleOf(l());
          const short = (): number => Math.min(l().bw, l().bh);
          const w = (): number => g().size.x * short();
          const h = (): number => g().size.y * short();
          const small = (): number => Math.min(w(), h());
          const at = (x: number, y: number): Vec2 => toStage(props.ctx.view(), maskToCanvas(l(), g(), s(), { x, y }));
          const k = (): number => zoomOf(props.ctx.view());
          /** Stage pixels in mask units, down the mask's own axis. */
          const px = (n: number): number => n / Math.max(1e-6, k() * Math.abs(s().y));
          const matrix = (): string => {
            const p = toStage(props.ctx.view(), { x: l().cx, y: l().cy });
            return `translate(${p.x} ${p.y}) rotate(${l().rot}) scale(${k() * s().x} ${k() * s().y}) translate(${(g().center.x * l().bw) / 2} ${(g().center.y * l().bh) / 2}) rotate(${g().rot})`;
          };
          const far = (): number => l().bw + l().bh;
          const line = (y: number): JSX.Element => (
            <line class="mask-outline" x1={-far()} x2={far()} y1={y} y2={y} onPointerDown={(e) => start(e, 'center')} />
          );
          const lines = (): boolean => g().shape === 'linear' || g().shape === 'mirror';
          /** Half height of the drawn shape. */
          const half = (): number => (g().shape === 'linear' ? 0 : h() / 2);
          const spin = (): Vec2 => at(0, -half() - px(24));
          const soft = (): Vec2 => at(0, half() + px(14 + g().feather * 0.4));
          return (
            <g class="mask">
              <g transform={matrix()}>
                <Switch>
                  <Match when={g().shape === 'circle'}>
                    <ellipse rx={w() / 2} ry={h() / 2} class="mask-outline" onPointerDown={(e) => start(e, 'center')} />
                  </Match>
                  <Match when={g().shape === 'rectangle'}>
                    <rect
                      x={-w() / 2}
                      y={-h() / 2}
                      width={w()}
                      height={h()}
                      rx={((g().round / 100) * small()) / 2}
                      class="mask-outline"
                      onPointerDown={(e) => start(e, 'center')}
                    />
                  </Match>
                  <Match when={g().shape === 'heart'}>
                    <path
                      d="M0 .5L.5 0A.35355 .35355 0 0 0 0-.5A.35355 .35355 0 0 0-.5 0Z"
                      transform={`scale(${small()})`}
                      class="mask-outline"
                      onPointerDown={(e) => start(e, 'center')}
                    />
                  </Match>
                  <Match when={g().shape === 'star'}>
                    <path
                      d={`M${STAR}Z`}
                      transform={`scale(${small()})`}
                      class="mask-outline"
                      onPointerDown={(e) => start(e, 'center')}
                    />
                  </Match>
                  <Match when={g().shape === 'path'}>
                    <path
                      d={outline(points(l()), g().size, short())}
                      class="mask-outline"
                      onPointerDown={(e) => start(e, 'center')}
                      onDblClick={(e) => addPoint(e, l())}
                    />
                  </Match>
                  <Match when={g().shape === 'linear'}>{line(0)}</Match>
                  <Match when={g().shape === 'mirror'}>
                    {line(-h() / 2)}
                    {line(h() / 2)}
                  </Match>
                </Switch>
              </g>
              <Show when={g().shape === 'path'}>
                <PathPoints layer={l()} geo={g()} short={short()} at={at} drag={dragPoint} remove={removePoint} />
              </Show>
              <Show when={lines()}>
                <circle
                  cx={at(0, 0).x}
                  cy={at(0, 0).y}
                  r={6}
                  class="mask-handle move"
                  onPointerDown={(e) => start(e, 'center')}
                />
              </Show>
              <Show when={g().shape !== 'linear'}>
                <circle
                  cx={at(lines() ? 0 : w() / 2, h() / 2).x}
                  cy={at(lines() ? 0 : w() / 2, h() / 2).y}
                  r={6}
                  class="mask-handle"
                  onPointerDown={(e) => start(e, 'size')}
                />
              </Show>
              <circle cx={spin().x} cy={spin().y} r={6} class="mask-handle" onPointerDown={(e) => start(e, 'rotate')} />
              <polygon
                points="0,-7 -7,5 7,5"
                transform={`translate(${soft().x} ${soft().y}) rotate(${l().rot + g().rot})`}
                class="mask-feather"
                onPointerDown={(e) => start(e, 'feather')}
              />
            </g>
          );
        }}
      </Show>
    </>
  );
}
