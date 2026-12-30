// A short look at the parts of the editor. It can be left at any time.
import { Show, createEffect, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { setUi, ui } from '../core/store/ui';
import { pref, setPref } from '../core/library';
import { rtl, t } from '../core/i18n';
import { clamp } from '../core/util';

interface Step {
  at: string;
  title: string;
  text: string;
}

const STEPS: Step[] = [
  {
    at: '[data-tour=assets]',
    title: t('Your material'),
    text: t(
      'Import videos, pictures and sound here, or drop files anywhere in the window. The other tabs hold texts, stickers, effects and transitions.',
    ),
  },
  {
    at: '[data-tour=timeline]',
    title: t('The timeline'),
    text: t(
      'Drag things here. Drag a clip to move it and its edges to shorten it. Ctrl+B cuts at the playhead, Ctrl and the wheel zoom.',
    ),
  },
  {
    at: '[data-tour=player]',
    title: t('The player'),
    text: t('Space plays and stops. Drag texts and stickers in the picture; click a text twice to write.'),
  },
  {
    at: '[data-tour=inspector]',
    title: t('The details'),
    text: t(
      'Everything about the selected clip: size, colour, speed, sound, animation. The diamond beside a value sets a keyframe.',
    ),
  },
  {
    at: '[data-tour=export]',
    title: t('Export'),
    text: t('Makes the video file. You can go on editing meanwhile. Every command can also be found with Ctrl+K.'),
  },
];

/** Shows the tour the first time a project is open. */
export const offerTour = (): void => {
  if (pref('tour', '') !== 'done') setUi('tour', 0);
};

export function Tour(): JSX.Element {
  const [box, setBox] = createSignal<DOMRect | null>(null);
  let card!: HTMLDivElement;
  const step = (): Step | undefined => (ui.tour === null ? undefined : STEPS[ui.tour]);
  const close = (): void => {
    setUi('tour', null);
    setPref('tour', 'done');
  };
  const next = (d: number): void => {
    const i = (ui.tour ?? 0) + d;
    if (i >= STEPS.length) close();
    else setUi('tour', Math.max(0, i));
  };
  const measure = (): void => {
    const el = document.querySelector(step()?.at ?? 'none');
    setBox(el ? el.getBoundingClientRect() : null);
  };
  createEffect(() => {
    if (!step()) return;
    measure();
    queueMicrotask(() => card?.querySelector<HTMLElement>('.primary')?.focus());
  });
  onMount(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (ui.tour === null) return;
      if (e.key === 'Escape') close();
      else if (e.key === (rtl ? 'ArrowLeft' : 'ArrowRight')) next(1);
      else if (e.key === (rtl ? 'ArrowRight' : 'ArrowLeft')) next(-1);
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener('resize', measure);
    window.addEventListener('keydown', onKey, true);
    onCleanup(() => {
      window.removeEventListener('resize', measure);
      window.removeEventListener('keydown', onKey, true);
    });
  });
  const place = (): JSX.CSSProperties => {
    const b = box();
    const [w, h] = [320, 190];
    if (!b) return { left: `${(window.innerWidth - w) / 2}px`, top: `${(window.innerHeight - h) / 2}px` };
    const below = b.bottom + 12 + h < window.innerHeight;
    const above = b.top - 12 - h > 0;
    const beside = b.right + 12 + w < window.innerWidth;
    const x = below || above ? b.left + b.width / 2 - w / 2 : beside ? b.right + 12 : b.left - w - 12;
    const y = below ? b.bottom + 12 : above ? b.top - 12 - h : b.top + b.height / 2 - h / 2;
    return {
      left: `${clamp(x, 8, window.innerWidth - w - 8)}px`,
      top: `${clamp(y, 8, window.innerHeight - h - 8)}px`,
    };
  };
  return (
    <Show when={step()}>
      {(s) => (
        <Portal>
          <div class="tour">
            <Show when={box()}>
              {(b) => (
                <div
                  class="tour-hole"
                  style={{
                    left: `${b().left - 3}px`,
                    top: `${b().top - 3}px`,
                    width: `${b().width + 6}px`,
                    height: `${b().height + 6}px`,
                  }}
                />
              )}
            </Show>
            <div
              class="tour-card"
              role="dialog"
              aria-modal="true"
              aria-label={s().title}
              aria-describedby="tour-text"
              ref={card}
              style={place()}
            >
              <b>{s().title}</b>
              <p id="tour-text">{s().text}</p>
              <footer>
                <span class="muted">
                  {(ui.tour ?? 0) + 1} / {STEPS.length}
                </span>
                <span style={{ flex: 1 }} />
                <button class="btn" onClick={close}>
                  {t('Skip')}
                </button>
                <button class="btn primary" onClick={() => next(1)}>
                  {ui.tour === STEPS.length - 1 ? t('Done') : t('Next')}
                </button>
              </footer>
            </div>
          </div>
        </Portal>
      )}
    </Show>
  );
}
