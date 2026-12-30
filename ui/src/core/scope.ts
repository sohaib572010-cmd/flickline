// Compound clips are opened in place: the timeline, the player and every
// command then work on what is inside, and a trail leads back.
import { batch } from 'solid-js';
import { run, selectedClips, zoomFit } from './actions';
import { api } from './ipc';
import type { Clip, Command } from './ipc/model';
import { finishLive } from './live';
import { serial } from './sync';
import { clipsOf, collectMedia, loadSnapshot, project, setProject, trackList } from './store/project';
import { t } from './i18n';
import { setUi, toast, ui } from './store/ui';

/** How the outer timelines were looked at, to come back to. */
const views: { pxPerSec: number; scrollX: number; scrollY: number }[] = [];

/** Opens the timeline inside a compound clip (`path` from the outermost one); empty: the main one. */
export async function openScope(path: string[]): Promise<void> {
  await finishLive();
  await serial(async () => {
    const from = project.scope.map((s) => s.id);
    if (from.join() === path.join()) return;
    const outside = new Set(project.usedOutside);
    for (const c of Object.values(project.clips)) collectMedia(c.kind, outside);
    const view = { pxPerSec: ui.pxPerSec, scrollX: ui.scrollX, scrollY: ui.scrollY };
    try {
      const snapshot = await api().openScope(path);
      batch(() => {
        setUi({
          selection: [],
          selectedTransition: null,
          selectedKeys: [],
          inPoint: null,
          outPoint: null,
          expanded: [],
          sourcePreviewId: null,
          multicamView: false,
        });
        loadSnapshot(snapshot);
        setProject('usedOutside', path.length ? [...outside] : []);
      });
      api().setLoop(null);
      if (path.length > from.length) {
        views[from.length] = view;
        zoomFit();
      } else setUi(views[path.length] ?? {});
    } catch (e) {
      toast(String(e), 'error');
    }
  });
}

export const openCompound = (id: string): Promise<void> => openScope([...project.scope.map((s) => s.id), id]);

/** What concerns the whole project (export, cover) starts from the main timeline. */
export const mainTimeline = (): Promise<void> => (project.scope.length ? openScope([]) : Promise.resolve());

const target = (): Clip | undefined => {
  const all = selectedClips().filter((c) => c.kind.type === 'compound');
  return all.length === 1 ? all[0] : undefined;
};
/** One compound clip and something else are selected. */
export const canJoin = (): boolean => selectedClips().length > 1 && !!target();

/** Moves the other selected clips into the compound clip, where they are now. */
export async function joinCompound(): Promise<void> {
  const into = target();
  if (into?.kind.type !== 'compound') return;
  const { sourceIn, rate } = into.kind;
  const others = trackList()
    .flatMap((t) => clipsOf(t.id))
    .filter((c) => ui.selection.includes(c.id) && c.id !== into.id);
  if (!others.length) return;
  const commands: Command[] = [
    { type: 'deleteClips', ids: others.map((c) => c.id), ripple: false },
    ...others.map((c): Command => {
      const { trackId: _, ...clip } = c;
      const at = Math.max(0, Math.round(sourceIn + (c.start - into.start) * rate));
      return {
        type: 'inCompound',
        path: [into.id],
        command: {
          type: 'insertClips',
          at,
          track: { type: 'auto' },
          clips: [{ ...clip, link: null, attachedTo: null, transitionOut: null }],
          mode: 'auto',
        },
      };
    }),
  ];
  await run({ type: 'batch', label: t('Move into compound clip'), commands });
}
