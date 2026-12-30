// Pictures computed ahead of time: rendered parts of the timeline and smooth
// slow motion.
import { createEffect, createRoot, createSignal, on } from 'solid-js';
import { api } from './ipc';
import type { RenderedRange } from './ipc/backend';
import { project } from './store/project';
import { t } from './i18n';
import { toast, ui } from './store/ui';

const [renderedRanges, setRanges] = createSignal<RenderedRange[]>([]);
export { renderedRanges };

/** The in/out range, or what the selected clips cover. */
function wanted(): { start: number; duration: number } | null {
  if (ui.inPoint !== null || ui.outPoint !== null) {
    const ends = Object.values(project.clips).map((c) => c.start + c.duration);
    const start = ui.inPoint ?? 0;
    return { start, duration: (ui.outPoint ?? Math.max(0, ...ends)) - start };
  }
  const clips = ui.selection.flatMap((id) => project.clips[id] ?? []);
  if (!clips.length) return null;
  const start = Math.min(...clips.map((c) => c.start));
  return { start, duration: Math.max(...clips.map((c) => c.start + c.duration)) - start };
}

export async function renderRange(): Promise<void> {
  const r = wanted();
  if (!r || r.duration <= 0) {
    toast(t('Select clips or set an in/out range first'));
    return;
  }
  try {
    await api().renderRange(r);
  } catch (e) {
    toast(String(e), 'error');
  }
}

export async function clearRendered(): Promise<void> {
  try {
    await api().clearRendered();
  } catch (e) {
    toast(String(e), 'error');
  }
}

/** What the computed pictures of each smooth clip depend on. */
const smoothClips = (): string =>
  Object.values(project.clips)
    .flatMap((c) =>
      c.kind.type === 'media' && c.kind.smooth
        ? [JSON.stringify([c.id, c.kind.sourceIn, c.duration, c.kind.speed, c.kind.media])]
        : [],
    )
    .join();

export function installRendered(): () => void {
  const un = api().onRenderedRanges(setRanges);
  return createRoot((dispose) => {
    let timer = 0;
    createEffect(
      on(
        () => project.id,
        () => {
          setRanges([]);
          if (project.open)
            void api()
              .renderedRanges()
              .then(setRanges, () => undefined);
        },
      ),
    );
    // A clip that was trimmed or slowed further needs more pictures.
    createEffect(
      on(smoothClips, (list) => {
        window.clearTimeout(timer);
        if (list)
          timer = window.setTimeout(
            () =>
              void api()
                .ensureProxies()
                .catch(() => undefined),
            1500,
          );
      }),
    );
    return () => {
      un();
      window.clearTimeout(timer);
      dispose();
    };
  });
}
