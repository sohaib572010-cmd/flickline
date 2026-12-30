// Before/after line: left of it the preview shows clips without colour work.
import { Show, createEffect, on, onCleanup, type JSX } from 'solid-js';
import { api } from '../../core/ipc';
import { dragPointer } from '../../core/pointer';
import { setUi, ui } from '../../core/store/ui';
import { t } from '../../core/i18n';
import type { StageCtx } from './stage';

export function CompareLine(props: { ctx: StageCtx }): JSX.Element {
  let raf = 0;
  const v = () => props.ctx.view();
  const move = (x: number): void => setUi('compare', Math.max(0, Math.min(1, x)));
  createEffect(
    on(
      () => ui.compare,
      (x, before) => {
        if (x === null && before === undefined) return;
        cancelAnimationFrame(raf);
        raf = requestAnimationFrame(() => api().setCompare(x));
      },
    ),
  );
  onCleanup(() => {
    cancelAnimationFrame(raf);
    if (ui.compare !== null) api().setCompare(null);
  });
  const down = (e: PointerEvent & { currentTarget: HTMLElement }): void => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const start = ui.compare ?? 0.5;
    const x0 = e.clientX;
    dragPointer(e.currentTarget, e, {
      move: (ev) => move(start + (ev.clientX - x0) / Math.max(1, v().rw)),
      up: () => undefined,
      cancel: () => move(start),
    });
  };
  return (
    <Show when={ui.compare !== null}>
      <div
        class="compare-line"
        role="slider"
        tabIndex={0}
        aria-label={t('Compare before and after')}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round((ui.compare ?? 0) * 100)}
        style={{ left: `${v().rx + v().rw * (ui.compare ?? 0)}px`, top: `${v().ry}px`, height: `${v().rh}px` }}
        onPointerDown={down}
        onDblClick={() => move(0.5)}
        onKeyDown={(e) => {
          if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
          e.preventDefault();
          e.stopPropagation();
          move((ui.compare ?? 0.5) + (e.key === 'ArrowLeft' ? -0.02 : 0.02));
        }}
      >
        <span class="tag before">{t('Before')}</span>
        <span class="tag after">{t('After')}</span>
      </div>
    </Show>
  );
}
