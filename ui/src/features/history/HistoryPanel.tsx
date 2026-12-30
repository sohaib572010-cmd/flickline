// Every step of this session; a click goes back or forward to it.
import { For, Show, createEffect, createResource, on, type JSX } from 'solid-js';
import { historyJump } from '../../core/actions';
import { api } from '../../core/ipc';
import { project } from '../../core/store/project';
import { t, tMessage } from '../../core/i18n';
import './history.css';

export function HistoryPanel(): JSX.Element {
  const [data] = createResource(
    () => (project.open ? { rev: project.rev } : null),
    () => api().history(),
  );
  let list!: HTMLOListElement;
  createEffect(
    on(data, () =>
      queueMicrotask(() => list.querySelector('[aria-current="step"]')?.scrollIntoView({ block: 'nearest' })),
    ),
  );
  return (
    <ol class="history" ref={list}>
      <Show when={data.latest}>
        {(h) => (
          <For each={[t('Opened project'), ...h().labels.map(tMessage)]}>
            {(label, i) => (
              <li>
                <button
                  class={i() > h().applied ? 'undone' : ''}
                  {...(i() === h().applied ? { 'aria-current': 'step' as const } : {})}
                  onClick={() => i() !== h().applied && void historyJump(i())}
                >
                  <span class="mono muted">{i()}</span>
                  {label}
                </button>
              </li>
            )}
          </For>
        )}
      </Show>
    </ol>
  );
}
