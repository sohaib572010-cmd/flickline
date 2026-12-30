// Waveform, parade, vectorscope and histogram of the picture in the player.
import { For, Show, createEffect, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import type { PreviewFrame } from '../../core/ipc/backend';
import { onShownFrame } from '../../core/shownFrame';
import { setUi, ui } from '../../core/store/ui';
import { SCOPE_SIZE, drawScope, sample, type Samples, type ScopeKind } from './measure';
import { t } from '../../core/i18n';
import './scopes.css';

const KINDS: { id: ScopeKind; label: string }[] = [
  { id: 'waveform', label: t('Waveform') },
  { id: 'parade', label: t('RGB parade') },
  { id: 'vector', label: t('Vectorscope') },
  { id: 'histogram', label: t('Histogram') },
];
/** At most this often. */
const EVERY_MS = 66;

export function Scopes(): JSX.Element {
  const [shown, setShown] = createSignal<Samples | null>(null);
  onMount(() => {
    let timer = 0;
    let next: PreviewFrame | null = null;
    let at = 0;
    const measure = (): void => {
      timer = 0;
      if (!next) return;
      at = performance.now();
      setShown(sample(next));
      next = null;
    };
    const off = onShownFrame((f) => {
      next = f;
      timer ||= window.setTimeout(measure, Math.max(0, EVERY_MS - (performance.now() - at)));
    });
    onCleanup(() => {
      off();
      window.clearTimeout(timer);
    });
  });
  const on = (id: ScopeKind): boolean => ui.scopes.includes(id);
  return (
    <div class="scopes">
      <div class="scope-pick">
        <For each={KINDS}>
          {(k) => (
            <button
              class={`chip ${on(k.id) ? 'on' : ''}`}
              aria-pressed={on(k.id)}
              onClick={() => setUi('scopes', on(k.id) ? ui.scopes.filter((x) => x !== k.id) : [...ui.scopes, k.id])}
            >
              {k.label}
            </button>
          )}
        </For>
      </div>
      <div class="scope-row">
        <For each={KINDS.filter((k) => on(k.id))}>{(k) => <Scope kind={k.id} label={k.label} data={shown()} />}</For>
      </div>
    </div>
  );
}

function Scope(props: { kind: ScopeKind; label: string; data: Samples | null }): JSX.Element {
  let el!: HTMLCanvasElement;
  // eslint-disable-next-line solid/reactivity -- a scope keeps its kind
  const [w, h] = SCOPE_SIZE[props.kind];
  const img = new ImageData(w, h);
  createEffect(() => {
    const d = props.data;
    if (!d) return;
    drawScope(props.kind, d, img);
    el.getContext('2d')?.putImageData(img, 0, 0);
  });
  return (
    <figure class={`scope ${props.kind}`}>
      <div class="screen" style={{ 'aspect-ratio': `${w} / ${h}` }}>
        <canvas ref={el} width={w} height={h} role="img" aria-label={props.label} />
        <Show when={props.kind === 'waveform' || props.kind === 'parade'}>
          <For each={[0, 25, 50, 75, 100]}>{(v) => <i class="line" style={{ bottom: `${v}%` }} data-v={v} />}</For>
        </Show>
        <Show when={props.kind === 'vector'}>
          <svg viewBox="-1 -1 2 2" aria-hidden="true">
            <circle r="0.75" />
            <circle r="0.375" />
            <path d="M-1 0H1M0 -1V1" />
            {/* Where skin of any tone lies. */}
            <path class="skin" d="M0 0L-0.42 -0.86" />
          </svg>
        </Show>
      </div>
      <figcaption>{props.label}</figcaption>
    </figure>
  );
}
