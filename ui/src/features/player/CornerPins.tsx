// The four corners of a clip with corner pin on (screen replacement).
import { For, Show, type JSX } from 'solid-js';
import type { Vec2 } from '../../core/ipc/model';
import { beginLive } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { animStep, getPath, shownV } from '../../core/props';
import { rotate, toLocal, type SceneLayer } from '../../core/scene';
import { playhead, playing } from '../../core/store/playback';
import { t } from '../../core/i18n';
import { selectedLayers, toCanvas, toStage, type StageCtx } from './stage';

export const PIN = 'kind.visual.cornerPin';
const CORNERS = [
  ['tl', -1, -1],
  ['tr', 1, -1],
  ['br', 1, 1],
  ['bl', -1, 1],
] as const;

export function CornerPins(props: { ctx: StageCtx }): JSX.Element {
  const layer = (): SceneLayer | undefined => {
    const ls = selectedLayers();
    const l = ls.length === 1 && !playing() ? ls[0] : undefined;
    return l && getPath(l.clip, PIN) ? l : undefined;
  };
  const at = (l: SceneLayer, id: string, sx: number, sy: number): Vec2 => {
    const d = shownV(l.clip, `${PIN}.${id}`);
    const q = rotate((sx / 2 + d.x) * l.w, (sy / 2 + d.y) * l.h, l.rot);
    return toStage(props.ctx.view(), { x: l.cx + q.x, y: l.cy + q.y });
  };
  const drag = (e: PointerEvent, l: SceneLayer, id: string): void => {
    if (e.button !== 0 || l.locked) return;
    e.preventDefault();
    e.stopPropagation();
    const path = `${PIN}.${id}`;
    const from = shownV(l.clip, path);
    const p0 = toLocal(l, toCanvas(props.ctx, e));
    const now = playhead();
    const edit = beginLive(t('Corner pin'));
    dragPointer(e.currentTarget as Element, e, {
      move: (ev) => {
        const p = toLocal(l, toCanvas(props.ctx, ev));
        const v = { x: from.x + (p.x - p0.x) / l.w, y: from.y + (p.y - p0.y) / l.h };
        const s = animStep(l.clip, path, v, now);
        edit.update(s.commands, { overrides: s.overrides ?? {} });
      },
      up: () => void edit.commit(),
      cancel: () => edit.cancel(),
    });
  };
  return (
    <Show when={layer()}>
      {(l) => (
        <g class="corner-pin">
          <polygon
            points={CORNERS.map(([id, x, y]) => at(l(), id, x, y))
              .map((p) => `${p.x},${p.y}`)
              .join(' ')}
          />
          <For each={CORNERS}>
            {([id, x, y]) => (
              <g
                class="crop-grip"
                data-handle={`pin-${id}`}
                transform={`translate(${at(l(), id, x, y).x} ${at(l(), id, x, y).y})`}
                onPointerDown={(e) => drag(e, l(), id)}
              >
                <circle class="hit" r={13} />
                <rect x={-6} y={-6} width={12} height={12} rx={2} />
              </g>
            )}
          </For>
        </g>
      )}
    </Show>
  );
}
