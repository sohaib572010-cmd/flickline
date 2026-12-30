// The way a picture takes between its position keyframes. The path is sampled,
// so it shows the easing's real track; dots drag, double-click adds or removes,
// Alt+drag on a dot pulls out handles that bend the path.
import { For, Index, Show, createMemo, type JSX } from 'solid-js';
import { run } from '../../core/actions';
import type { Command, Vec2 } from '../../core/ipc/model';
import { beginLive, liveOnly } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { evalV, type AnimV } from '../../core/props';
import { toPosition } from '../../core/arrange';
import { canvasH, canvasW, visualOf } from '../../core/scene';
import { seek } from '../../core/actions';
import { playing } from '../../core/store/playback';
import { project, type ClipState } from '../../core/store/project';
import { ui } from '../../core/store/ui';
import { t, t as tr } from '../../core/i18n';
import { toCanvas, toStage, type StageCtx } from './stage';

const POS = 'kind.visual.position';

type Key = NonNullable<AnimV['keyframes']>[number];

export function MotionPath(props: { ctx: StageCtx }): JSX.Element {
  const clip = createMemo((): ClipState | undefined => {
    const c = ui.selection.length === 1 ? project.clips[ui.selection[0] ?? ''] : undefined;
    const pos = visualOf(c)?.position as AnimV | undefined;
    return !playing() && !ui.multicamView && !ui.sourcePreviewId && (pos?.keyframes?.length ?? 0) > 1 ? c : undefined;
  });
  const anim = (c: ClipState): AnimV => {
    const a = visualOf(c)?.position as AnimV;
    const o = liveOnly<Key[]>(c.id, 'motion');
    return o ? { ...a, keyframes: o } : a;
  };
  const at = (v: Vec2): Vec2 =>
    toStage(props.ctx.view(), { x: canvasW() * 0.5 * (1 + v.x), y: canvasH() * 0.5 * (1 + v.y) });
  const samples = (c: ClipState): { t: number; p: Vec2 }[] => {
    const a = anim(c);
    const ks = a.keyframes ?? [];
    const out: { t: number; p: Vec2 }[] = [];
    for (let i = 0; i + 1 < ks.length; i++) {
      const [t0, t1] = [ks[i]?.t ?? 0, ks[i + 1]?.t ?? 0];
      for (let j = i ? 1 : 0; j <= 16; j++) {
        const t = t0 + ((t1 - t0) * j) / 16;
        out.push({ t, p: at(evalV(a, t)) });
      }
    }
    return out;
  };
  const drag = (e: PointerEvent, c: ClipState, id: string, t: number): void => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const x0 = e.clientX;
    const y0 = e.clientY;
    const keys = anim(c).keyframes ?? [];
    let edit: ReturnType<typeof beginLive> | null = null;
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        if (!edit && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 3) return;
        edit ??= beginLive(tr('Move keyframe'));
        const p = toCanvas(props.ctx, ev);
        const value = toPosition(p.x, p.y);
        edit.update([{ type: 'setKeyframe', clip: c.id, path: POS, t, value, interp: null }], {
          overrides: { [c.id]: { motion: keys.map((k) => (k.id === id ? { ...k, value } : k)) } },
        });
      },
      up: () => (edit ? void edit.commit() : seek(c.start + t)),
      cancel: () => edit?.cancel(),
    });
  };
  const write = (c: ClipState, keyframes: Key[]): Command => ({
    type: 'setClipProps',
    id: c.id,
    patch: { kind: { visual: { position: { keyframes } } } },
  });
  /** Bends the path at a keyframe; the other handle turns along unless Alt is held. */
  const bend = (e: PointerEvent, c: ClipState, id: string, side: 'in' | 'out', pull = false): void => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const keys = JSON.parse(JSON.stringify(anim(c).keyframes ?? [])) as Key[];
    const key = keys.find((k) => k.id === id);
    if (!key) return;
    const other = side === 'in' ? 'out' : 'in';
    const was = key.spatial ?? { in: { x: 0, y: 0 }, out: { x: 0, y: 0 } };
    let edit: ReturnType<typeof beginLive> | null = null;
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        edit ??= beginLive(t('Bend path'));
        const p = toCanvas(props.ctx, ev);
        const v = toPosition(p.x, p.y);
        const d = { x: v.x - key.value.x, y: v.y - key.value.y };
        const [w, h] = [canvasW(), canvasH()];
        const len = Math.hypot(d.x * w, d.y * h);
        const far = pull ? len : Math.hypot(was[other].x * w, was[other].y * h);
        const q = len > 0 ? -far / len : 0;
        const spatial = {
          ...was,
          [side]: d,
          ...((pull || !ev.altKey) && { [other]: { x: d.x * q, y: d.y * q } }),
        };
        const next = keys.map((k) => (k.id === id ? { ...k, spatial } : k));
        edit.update([write(c, next)], { overrides: { [c.id]: { motion: next } } });
      },
      up: () => void edit?.commit(),
      cancel: () => edit?.cancel(),
    });
  };
  const straighten = (c: ClipState, id: string): void =>
    void run(
      write(
        c,
        (anim(c).keyframes ?? []).map((k) => {
          if (k.id !== id) return k;
          const { spatial: _, ...rest } = k;
          return rest;
        }),
      ),
    );
  const insert = (e: MouseEvent, c: ClipState): void => {
    e.stopPropagation();
    const r = props.ctx.host().getBoundingClientRect();
    const [x, y] = [e.clientX - r.left, e.clientY - r.top];
    const near = samples(c).reduce((a, b) =>
      Math.hypot(b.p.x - x, b.p.y - y) < Math.hypot(a.p.x - x, a.p.y - y) ? b : a,
    );
    const t = Math.round(near.t);
    void run({ type: 'setKeyframe', clip: c.id, path: POS, t, value: evalV(anim(c), t), interp: null });
  };
  return (
    <Show when={clip()}>
      {(c) => {
        const d = (): string =>
          samples(c())
            .map((s) => `${s.p.x.toFixed(1)},${s.p.y.toFixed(1)}`)
            .join(' ');
        return (
          <g class="motion">
            <polyline points={d()} class="motion-hit" onDblClick={(e) => insert(e, c())} />
            <polyline points={d()} class="motion-path" />
            <Index each={anim(c()).keyframes ?? []}>
              {(k) => (
                <>
                  <Show when={k().spatial}>
                    {(s) => (
                      <For each={['in', 'out'] as const}>
                        {(side) => {
                          const end = (): Vec2 => at({ x: k().value.x + s()[side].x, y: k().value.y + s()[side].y });
                          return (
                            <>
                              <line
                                class="motion-arm"
                                x1={at(k().value).x}
                                y1={at(k().value).y}
                                x2={end().x}
                                y2={end().y}
                              />
                              <circle
                                class="motion-handle"
                                cx={end().x}
                                cy={end().y}
                                r={4}
                                onPointerDown={(e) => bend(e, c(), k().id, side)}
                                onDblClick={(e) => {
                                  e.stopPropagation();
                                  straighten(c(), k().id);
                                }}
                              >
                                <title>{t('Drag to bend the path, double-click to straighten it')}</title>
                              </circle>
                            </>
                          );
                        }}
                      </For>
                    )}
                  </Show>
                  <circle
                    cx={at(k().value).x}
                    cy={at(k().value).y}
                    r={5}
                    class="motion-dot"
                    onPointerDown={(e) => (e.altKey ? bend(e, c(), k().id, 'out', true) : drag(e, c(), k().id, k().t))}
                    onDblClick={(e) => {
                      e.stopPropagation();
                      void run({ type: 'removeKeyframe', clip: c().id, path: POS, keyframe: k().id });
                    }}
                  >
                    <title>{t('Drag to move, Alt+drag to bend the path, double-click to remove')}</title>
                  </circle>
                </>
              )}
            </Index>
          </g>
        );
      }}
    </Show>
  );
}
