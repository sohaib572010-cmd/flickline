// Selection boxes, handles, guides and the readout over the canvas.
import { For, Show, createMemo, type JSX } from 'solid-js';
import { boundsOf, type SceneLayer } from '../../core/scene';
import { playing } from '../../core/store/playback';
import { liveOnly } from '../../core/live';
import { textSession } from '../../core/textSession';
import { resizeCursor } from './gizmoMath';
import { WRAP, startHandle, wrapBox } from './gestures';
import { ghosts, guides, hud, selectedLayers, toStage, zoomOf, type StageCtx } from './stage';

const CORNERS = [
  [-1, -1],
  [1, -1],
  [1, 1],
  [-1, 1],
] as const;

const SIDES: (readonly [number, number])[] = [
  [-1, 0],
  [1, 0],
];
const EDGES: (readonly [number, number])[] = [...SIDES, [0, -1], [0, 1]];

interface Box {
  cx: number;
  cy: number;
  w: number;
  h: number;
  rot: number;
}

export function Gizmo(props: { ctx: StageCtx; hover: SceneLayer | null }): JSX.Element {
  const layers = createMemo(() => ghosts() ?? selectedLayers());
  const toBox = (l: Pick<SceneLayer, 'cx' | 'cy' | 'w' | 'h' | 'rot'>): Box => {
    const v = props.ctx.view();
    const p = toStage(v, { x: l.cx, y: l.cy });
    const k = zoomOf(v);
    return { cx: p.x, cy: p.y, w: l.w * k, h: l.h * k, rot: l.rot };
  };
  const one = (): SceneLayer | undefined => (layers().length === 1 ? layers()[0] : undefined);
  /** The box with handles: the picture's own, or one around all of them. */
  const frame = createMemo((): Box | null => {
    const ls = layers();
    if (!ls.length) return null;
    const single = one();
    if (single) return toBox(single);
    const b = boundsOf(ls);
    return toBox({ cx: (b.x0 + b.x1) / 2, cy: (b.y0 + b.y1) / 2, w: b.x1 - b.x0, h: b.y1 - b.y0, rot: 0 });
  });
  const handles = (): boolean => !playing() && !ghosts() && layers().some((l) => !l.locked);
  const editing = (): boolean => !!textSession()?.canvas();
  const isText = (): boolean => {
    const t = one()?.clip.kind.type;
    return t === 'text' || t === 'caption';
  };
  const wrapsText = (l: SceneLayer): boolean => {
    const k = l.clip.kind;
    if (k.type !== 'text' && k.type !== 'caption') return false;
    return k.visual.rotate90 % 2 === 0 && k.style.orientation !== 'stacked' && k.style.curve === 0;
  };
  // Constant lists: the handle being dragged must stay the same element.
  const edges = createMemo((): typeof EDGES => {
    const l = one();
    if (!l) return [];
    if (!isText()) return EDGES;
    return wrapsText(l) ? SIDES : [];
  });
  const wrapW = (): number | null => {
    const l = one();
    if (!l || (!editing() && liveOnly(l.clip.id, WRAP) === undefined)) return null;
    const w = wrapBox(l);
    return w === null ? null : w * (l.w / Math.max(1e-6, l.bw)) * zoomOf(props.ctx.view());
  };
  const line = (p: Box): string => `translate(${p.cx} ${p.cy}) rotate(${p.rot})`;
  // Small boxes keep their handles apart.
  const hw = (b: Box): number => Math.max(b.w, 22) / 2;
  const hh = (b: Box): number => Math.max(b.h, 22) / 2;
  return (
    <>
      <Show when={!playing() && props.hover}>
        {(l) => {
          const b = (): Box => toBox(l());
          return (
            <rect class="hover-box" x={-b().w / 2} y={-b().h / 2} width={b().w} height={b().h} transform={line(b())} />
          );
        }}
      </Show>
      <For each={guides()}>
        {(g) => {
          const a = () => toStage(props.ctx.view(), g.axis === 'x' ? { x: g.at, y: g.from } : { x: g.from, y: g.at });
          const b = () => toStage(props.ctx.view(), g.axis === 'x' ? { x: g.at, y: g.to } : { x: g.to, y: g.at });
          return <line class="guide" x1={a().x} y1={a().y} x2={b().x} y2={b().y} />;
        }}
      </For>
      <Show when={layers().length > 1}>
        <For each={layers()}>
          {(l) => (
            <rect
              class="part-box"
              x={-toBox(l).w / 2}
              y={-toBox(l).h / 2}
              width={toBox(l).w}
              height={toBox(l).h}
              transform={line(toBox(l))}
            />
          )}
        </For>
      </Show>
      <Show when={frame()}>
        {(b) => (
          <g transform={line(b())} class={`gizmo ${editing() ? 'editing' : ''}`}>
            <Show when={wrapW()}>
              {(w) => <rect class="wrap-box" x={-w() / 2} y={-b().h / 2} width={w()} height={b().h} />}
            </Show>
            <rect
              class={`bbox ${one()?.locked ? 'locked' : ''}`}
              x={-b().w / 2}
              y={-b().h / 2}
              width={b().w}
              height={b().h}
            />
            <Show when={handles()}>
              <For each={edges()}>
                {([sx, sy]) => (
                  <g
                    class="handle"
                    data-handle={sx ? 'x' : 'y'}
                    transform={`translate(${sx * hw(b())} ${sy * hh(b())})`}
                    style={{ cursor: resizeCursor(sx, sy, b().rot) }}
                    onPointerDown={(e) => startHandle(e, props.ctx, layers(), 'edge', sx, sy)}
                  >
                    <circle class="hit" r={12} />
                    <rect x={sx ? -3 : -8} y={sx ? -8 : -3} width={sx ? 6 : 16} height={sx ? 16 : 6} rx={3} />
                  </g>
                )}
              </For>
              <For each={CORNERS}>
                {([sx, sy]) => (
                  <g
                    class="handle"
                    data-handle="corner"
                    transform={`translate(${sx * hw(b())} ${sy * hh(b())})`}
                    style={{ cursor: resizeCursor(sx, sy, b().rot) }}
                    onPointerDown={(e) => startHandle(e, props.ctx, layers(), 'corner', sx, sy)}
                  >
                    <circle class="hit" r={12} />
                    <circle r={5} />
                  </g>
                )}
              </For>
              <g
                transform={`translate(0 ${hh(b()) + 24})`}
                class="rotate"
                data-handle="rotate"
                onPointerDown={(e) => startHandle(e, props.ctx, layers(), 'rotate', 0, 1)}
              >
                <circle class="hit" r={14} />
                <circle r={9} />
                <path d="M -4 -1 A 4 4 0 1 1 1 4" fill="none" stroke="#111" stroke-width="1.6" />
              </g>
            </Show>
          </g>
        )}
      </Show>
      <Show when={hud()}>
        {(h) => {
          const w = (): number => h().text.length * 6.4 + 14;
          return (
            <g
              transform={`translate(${Math.min(h().x, props.ctx.view().w - w() - 4)} ${Math.min(h().y, props.ctx.view().h - 26)})`}
            >
              <rect class="hud-bg" width={w()} height={20} rx={4} />
              <text class="hud" x={7} y={14}>
                {h().text}
              </text>
            </g>
          );
        }}
      </Show>
    </>
  );
}
