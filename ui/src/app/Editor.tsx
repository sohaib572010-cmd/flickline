import { rtl } from '../core/i18n';
import { Show, onCleanup, onMount, type JSX } from 'solid-js';
import { TopBar } from './TopBar';
import { setUi, ui } from '../core/store/ui';
import { AssetPanel } from '../features/assets/AssetPanel';
import { Player } from '../features/player/Player';
import { Inspector } from '../features/inspector/Inspector';
import { Timeline } from '../features/timeline/Timeline';
import { KeyframePanel } from '../features/keyframes/KeyframePanel';
import { DockPanel } from './Dock';
import { clamp } from '../core/util';

function dragSplit(e: PointerEvent, axis: 'x' | 'y', apply: (delta: number, total: number) => void): void {
  e.preventDefault();
  const el = e.currentTarget as HTMLElement;
  el.setPointerCapture(e.pointerId);
  const start = axis === 'x' ? e.clientX : e.clientY;
  const total = axis === 'x' ? window.innerWidth : window.innerHeight;
  // The panels stand the other way round in a right-to-left language.
  const sign = axis === 'x' && rtl ? -1 : 1;
  const move = (ev: PointerEvent): void =>
    apply((sign * ((axis === 'x' ? ev.clientX : ev.clientY) - start)) / total, total);
  const up = (): void => {
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointerup', up);
  };
  el.addEventListener('pointermove', move);
  el.addEventListener('pointerup', up);
}

export function Editor(): JSX.Element {
  const startSizes = { ...ui.sizes };
  const remember = (): void => {
    Object.assign(startSizes, ui.sizes);
  };
  onMount(() => {
    const onRecord = (): void => setUi('dialog', 'record');
    window.addEventListener('flickline:record', onRecord);
    onCleanup(() => window.removeEventListener('flickline:record', onRecord));
  });
  return (
    <div class="editor">
      <TopBar />
      <div class="workspace">
        <div class="row-top" style={{ height: `${ui.sizes.top * 100}%` }}>
          <div
            class="card"
            data-tour="assets"
            style={{ width: `${ui.sizes.left * 100}%` }}
            onFocusIn={() => setUi('focus', 'panel')}
            onPointerDown={() => setUi('focus', 'panel')}
          >
            <AssetPanel />
          </div>
          <div
            class="splitter-v"
            onPointerDown={(e) => {
              remember();
              dragSplit(e, 'x', (d) => setUi('sizes', 'left', clamp(startSizes.left + d, 0.18, 0.6)));
            }}
          />
          <div class="card" data-tour="player" style={{ flex: 1 }} onPointerDown={() => setUi('focus', 'player')}>
            <Player />
          </div>
          <div
            class="splitter-v"
            onPointerDown={(e) => {
              remember();
              dragSplit(e, 'x', (d) => setUi('sizes', 'right', clamp(startSizes.right - d, 0.18, 0.5)));
            }}
          />
          <div
            class="card"
            data-tour="inspector"
            style={{ width: `${ui.sizes.right * 100}%` }}
            onFocusIn={() => setUi('focus', 'inspector')}
            onPointerDown={() => setUi('focus', 'inspector')}
          >
            <Inspector />
          </div>
        </div>
        <div
          class="splitter-h"
          onPointerDown={(e) => {
            remember();
            dragSplit(e, 'y', (d) => setUi('sizes', 'top', clamp(startSizes.top + d, 0.25, 0.8)));
          }}
        />
        <Show when={ui.keyframePanel}>
          <div
            class="card kf-card"
            style={{ height: '190px', flex: 'none' }}
            onPointerDown={() => setUi('focus', 'timeline')}
          >
            <KeyframePanel />
          </div>
        </Show>
        <Show when={ui.dock}>
          <DockPanel />
        </Show>
        <div class="card timeline-card" data-tour="timeline" onPointerDown={() => setUi('focus', 'timeline')}>
          <Timeline />
        </div>
      </div>
    </div>
  );
}
