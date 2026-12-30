// The panel between the player and the timeline: mixer, scopes or history.
import { For, Match, Switch, type JSX } from 'solid-js';
import { Icon } from '../components/Icon';
import { dragPointer } from '../core/pointer';
import { setUi, ui, type Dock } from '../core/store/ui';
import { clamp } from '../core/util';
import { HistoryPanel } from '../features/history/HistoryPanel';
import { MixerPanel } from '../features/mixer/MixerPanel';
import { t } from '../core/i18n';
import { Scopes } from '../features/scopes/Scopes';

const DOCKS: { id: Dock; label: string }[] = [
  { id: 'mixer', label: t('Mixer') },
  { id: 'scopes', label: t('Scopes') },
  { id: 'history', label: t('History') },
];

export function DockPanel(): JSX.Element {
  const resize = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    const from = ui.dockHeight;
    dragPointer(e.currentTarget as HTMLElement, e, {
      move: (m) => setUi('dockHeight', clamp(from + e.clientY - m.clientY, 160, window.innerHeight * 0.6)),
      up: () => undefined,
      cancel: () => undefined,
    });
  };
  return (
    <>
      <div
        class="card dock"
        style={{ height: `${ui.dockHeight}px` }}
        onPointerDown={() => setUi('focus', 'inspector')}
        onFocusIn={() => setUi('focus', 'inspector')}
      >
        <div class="dock-grip" onPointerDown={resize} />
        <div class="dock-head" role="tablist">
          <For each={DOCKS}>
            {(d) => (
              <button
                class={`tab ${ui.dock === d.id ? 'on' : ''}`}
                role="tab"
                aria-selected={ui.dock === d.id}
                onClick={() => setUi('dock', d.id)}
              >
                {d.label}
              </button>
            )}
          </For>
          <button
            class="icon-btn"
            aria-label={t('Close panel')}
            title={t('Close panel')}
            onClick={() => setUi('dock', null)}
          >
            <Icon name="X" size={14} />
          </button>
        </div>
        <div class="dock-body">
          <Switch>
            <Match when={ui.dock === 'mixer'}>
              <MixerPanel />
            </Match>
            <Match when={ui.dock === 'scopes'}>
              <Scopes />
            </Match>
            <Match when={ui.dock === 'history'}>
              <HistoryPanel />
            </Match>
          </Switch>
        </div>
      </div>
      <div style={{ height: 'var(--gutter)', flex: 'none' }} />
    </>
  );
}
