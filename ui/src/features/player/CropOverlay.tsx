// Crop handles on the canvas. While they are open the player shows the whole
// picture (a preview gesture); the crop itself is one command at the end.
import { For, Show, createEffect, createSignal, on, onCleanup, onMount, untrack, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { Slider } from '../../components/Slider';
import { CROP_RATIOS, FULL, cropping, dragRect, endCrop, fitRatio, type CropHandle } from '../../core/crop';
import type { Crop, Rect, Vec2 } from '../../core/ipc/model';
import { beginLive, type LiveEdit } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { getPath, propStep, setProp } from '../../core/props';
import { layerOf, rotate, toLocal, visualOf, type SceneLayer } from '../../core/scene';
import { project, type ClipState } from '../../core/store/project';
import { ui } from '../../core/store/ui';
import { t } from '../../core/i18n';
import { toCanvas, toStage, zoomOf, type StageCtx } from './stage';

const PATH = 'kind.visual.crop';
const HANDLES: [CropHandle, number, number][] = [
  ['nw', 0, 0],
  ['n', 0.5, 0],
  ['ne', 1, 0],
  ['e', 1, 0.5],
  ['se', 1, 1],
  ['s', 0.5, 1],
  ['sw', 0, 1],
  ['w', 0, 0.5],
];

export function CropOverlay(props: { ctx: StageCtx; bar: HTMLElement }): JSX.Element {
  return (
    <Show when={cropping()} keyed>
      {(id) => <Cropper id={id} ctx={props.ctx} bar={props.bar} />}
    </Show>
  );
}

function Cropper(props: { id: string; ctx: StageCtx; bar: HTMLElement }): JSX.Element {
  const clip = (): ClipState | undefined => project.clips[props.id];
  const before = untrack(() => {
    const c = clip();
    return ((c && getPath(c, PATH)) as Crop | undefined) ?? FULL;
  });
  const [rect, setRect] = createSignal<Rect>({ ...before.rect });
  const [ratio, setRatio] = createSignal<string | null>(before.ratio);
  const [angle, setAngle] = createSignal(before.rotation);
  let shown: LiveEdit | null = null;
  let done = false;
  /** Shows the whole picture; ends the mode when another edit takes over. */
  const uncover = (): void => {
    const c = clip();
    if (done || !c || (shown && !shown.closed)) return;
    shown = beginLive(t('Crop'), {
      kind: 'preview',
      onEnd: () => {
        // The window losing focus also ends previews: come back with it.
        if (!done && document.hasFocus()) endCrop();
      },
    });
    const s = propStep(c, PATH, FULL);
    shown.update(s.commands, { overrides: s.overrides ?? {} });
  };
  const close = (): void => {
    done = true;
    shown?.cancel();
    endCrop();
  };
  const confirm = (): void => {
    const c = clip();
    const r = rect();
    const round = (v: number): number => Math.round(v * 1e4) / 1e4;
    close();
    if (c)
      void setProp(c, PATH, {
        rect: { x: round(r.x), y: round(r.y), w: round(r.w), h: round(r.h) },
        ratio: ratio(),
        rotation: angle(),
      });
  };
  onMount(() => {
    uncover();
    const key = (e: KeyboardEvent): void => {
      if (e.key !== 'Escape' && e.key !== 'Enter') return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === 'Enter') confirm();
      else close();
    };
    window.addEventListener('keydown', key, true);
    window.addEventListener('focus', uncover);
    onCleanup(() => {
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('focus', uncover);
      done = true;
      shown?.cancel();
    });
  });
  createEffect(
    on(
      () => ui.selection.join(),
      () => close(),
      { defer: true },
    ),
  );

  const layer = (): SceneLayer | null => {
    const c = clip();
    return c ? layerOf(c) : null;
  };
  /** Size of the picture as it lies on the canvas before its quarter turns. */
  const flat = (l: SceneLayer): Vec2 => {
    const odd = (visualOf(l.clip)?.rotate90 ?? 0) % 2 === 1;
    return odd ? { x: l.h, y: l.w } : { x: l.w, y: l.h };
  };
  const aspect = (l: SceneLayer): number => {
    const f = flat(l);
    return f.x / Math.max(1e-6, f.y);
  };
  /** Offset from the picture's centre in its own axes → stage. */
  const place = (l: SceneLayer, x: number, y: number): Vec2 => {
    const v = visualOf(l.clip);
    let [a, b] = [v?.flipH ? -x : x, v?.flipV ? -y : y];
    for (let i = 0; i < (v?.rotate90 ?? 0) % 4; i++) [a, b] = [-b, a];
    const q = rotate(a, b, l.rot);
    return toStage(props.ctx.view(), { x: l.cx + q.x, y: l.cy + q.y });
  };
  /** Canvas point → offset from the centre in the picture's own axes. */
  const pull = (l: SceneLayer, p: Vec2): Vec2 => {
    const v = visualOf(l.clip);
    const q = toLocal(l, p);
    let [a, b] = [q.x, q.y];
    for (let i = 0; i < (v?.rotate90 ?? 0) % 4; i++) [a, b] = [b, -a];
    return { x: v?.flipH ? -a : a, y: v?.flipV ? -b : b };
  };
  /** A corner of the crop (0..1 inside it), turned about its middle. */
  const at = (l: SceneLayer, u: number, w: number): Vec2 => {
    const r = rect();
    const f = flat(l);
    const q = rotate((u - 0.5) * r.w * f.x, (w - 0.5) * r.h * f.y, -angle());
    return place(l, (r.x + r.w / 2 - 0.5) * f.x + q.x, (r.y + r.h / 2 - 0.5) * f.y + q.y);
  };
  const poly = (l: SceneLayer): string =>
    [at(l, 0, 0), at(l, 1, 0), at(l, 1, 1), at(l, 0, 1)].map((p) => `${p.x} ${p.y}`).join('L');
  const ratioOf = (): number | null => CROP_RATIOS.find((r) => r.id === ratio())?.value ?? null;

  const start = (e: PointerEvent, l: SceneLayer, handle: CropHandle): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    uncover();
    const r0 = rect();
    const f = flat(l);
    const p0 = pull(l, toCanvas(props.ctx, e));
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        const p = pull(l, toCanvas(props.ctx, ev));
        const d = rotate(p.x - p0.x, p.y - p0.y, angle());
        // Moving follows the picture, resizing the turned frame.
        const [dx, dy] = handle === 'move' ? [p.x - p0.x, p.y - p0.y] : [d.x, d.y];
        const lock = ratioOf() ?? (ev.shiftKey ? (r0.w * aspect(l)) / r0.h : null);
        setRect(dragRect(r0, handle, dx / f.x, dy / f.y, lock, aspect(l)));
      },
      up: () => undefined,
      cancel: () => setRect(r0),
    });
  };
  const choose = (id: string | null): void => {
    const l = layer();
    setRatio(id);
    const v = ratioOf();
    if (l && v !== null) setRect(fitRatio(rect(), v, aspect(l)));
  };

  return (
    <>
      <Show when={layer()}>
        {(l) => {
          const v = props.ctx.view;
          const k = (): number => zoomOf(v());
          return (
            <g class="crop-on-canvas" onPointerDown={(e) => e.stopPropagation()}>
              <path class="crop-shade" fill-rule="evenodd" d={`M0 0H${v().w}V${v().h}H0ZM${poly(l())}Z`} />
              <path class="crop-frame" d={`M${poly(l())}Z`} onPointerDown={(e) => start(e, l(), 'move')} />
              <For each={[1 / 3, 2 / 3]}>
                {(n) => (
                  <>
                    <line
                      class="crop-third"
                      x1={at(l(), n, 0).x}
                      y1={at(l(), n, 0).y}
                      x2={at(l(), n, 1).x}
                      y2={at(l(), n, 1).y}
                    />
                    <line
                      class="crop-third"
                      x1={at(l(), 0, n).x}
                      y1={at(l(), 0, n).y}
                      x2={at(l(), 1, n).x}
                      y2={at(l(), 1, n).y}
                    />
                  </>
                )}
              </For>
              <For each={HANDLES}>
                {([h, x, y]) => (
                  <g
                    class="crop-grip"
                    data-handle={`crop-${h}`}
                    transform={`translate(${at(l(), x, y).x} ${at(l(), x, y).y})`}
                    onPointerDown={(e) => start(e, l(), h)}
                  >
                    <circle class="hit" r={Math.max(12, 8 * Math.min(1, k()))} />
                    <circle r={h.length === 1 ? 4 : 6} />
                  </g>
                )}
              </For>
            </g>
          );
        }}
      </Show>
      <Portal mount={props.bar}>
        <div class="crop-bar" onPointerDown={(e) => e.stopPropagation()} onWheel={(e) => e.stopPropagation()}>
          <For each={CROP_RATIOS}>
            {(r) => (
              <button class={`chip ${ratio() === r.id ? 'on' : ''}`} onClick={() => choose(r.id)}>
                {r.label}
              </button>
            )}
          </For>
          <span class="straighten" title={t('Straighten')}>
            <Slider value={angle()} min={-45} max={45} step={0.5} onInput={setAngle} aria-label={t('Straighten')} />
            <span class="mono">{angle().toFixed(1)}°</span>
          </span>
          <button
            class="btn small"
            onClick={() => {
              setRect({ ...FULL.rect });
              setRatio(null);
              setAngle(0);
            }}
          >
            {t('Reset')}
          </button>
          <button class="btn small" title="Esc" onClick={close}>
            {t('Cancel')}
          </button>
          <button class="btn small primary" title="Enter" onClick={confirm}>
            {t('Crop')}
          </button>
        </div>
      </Portal>
    </>
  );
}
