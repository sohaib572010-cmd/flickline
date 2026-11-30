import { Match, Show, Switch, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { api } from '../core/ipc';
import * as A from '../core/actions';
import { closeMirror, loadSnapshot, project } from '../core/store/project';
import { setUi, toast, ui } from '../core/store/ui';
import { onClockSync } from '../core/store/playback';
import { registerAllCommands } from '../core/commands/defs';
import { installKeyHandler, setKeymapOverrides } from '../core/commands/registry';
import type { Context } from '../core/commands/keymap';
import { HomeScreen } from '../features/home/HomeScreen';
import { Editor } from './Editor';
import { PromptHost, promptOpen } from '../components/Prompt';

export async function openProject(id: string): Promise<void> {
  try {
    const p = await api().openProject(id);
    loadSnapshot(p);
    setUi({ view: 'editor', selection: [], scrollX: 0 });
  } catch (e) {
    toast(String(e), 'error');
  }
}

export async function newProject(): Promise<void> {
  const n = (await api().listProjects()).length + 1;
  const p = await api().createProject(`Project ${n}`);
  await openProject(p.id);
}

export async function goHome(): Promise<void> {
  if (project.open) await api().closeProject();
  closeMirror();
  setUi({ view: 'home', dialog: null });
}

export function App(): JSX.Element {
  const [dragging, setDragging] = createSignal(false);
  onMount(() => {
    registerAllCommands({
      newProject: () => void newProject(),
      goHome: () => void goHome(),
      quit: () => api().window.close(),
      save: () =>
        void api()
          .saveProject()
          .then(() => toast('Saved')),
    });
    void api().getKeymap().then(setKeymapOverrides);
    const contexts = (): Context[] => {
      const c: Context[] = ['global'];
      // Ordered from least to most specific (later contexts win conflicts).
      if (ui.focus === 'timeline' || ui.focus === 'panel') c.push('timeline');
      if (ui.focus === 'player') c.push('timeline', 'player');
      if (ui.focus === 'panel') c.push('media');
      if (ui.selectedKeyframe) c.push('keyframe');
      if (ui.dialog || promptOpen()) c.push('dialog');
      return c;
    };
    const unKeys = installKeyHandler(contexts);
    // Headless harness hook (scripts/bench-timeline.py), mock/dev builds only.
    if (api().kind === 'mock') {
      const w = window as unknown as { __flicklineBench?: Record<string, unknown> };
      w.__flicklineBench = {
        ...w.__flicklineBench,
        openProject,
        // Read-only state probe for UI harness assertions.
        state: () => ({
          clips: JSON.parse(JSON.stringify(project.clips)) as unknown,
          selection: [...ui.selection],
          txnOpen: A.txnIsOpen(),
        }),
      };
    }
    const unClock = api().onClock(onClockSync);
    const unPatch = api().onProjectPatch(A.applyExternalPatch);
    const unErr = api().onErrorToast((msg) => toast(msg, 'error'));
    const unDrop = api().onFileDrop((e) => {
      if (e.kind === 'drop') {
        setDragging(false);
        // Only real files: an in-page drag that carried a URL must not be
        // "imported" (the native handler reports every URI list as a drop).
        void importPaths(
          e.paths.filter((p) => p.startsWith('/')),
          e.position,
        );
      } else setDragging(e.kind === 'enter');
    });
    onCleanup(() => {
      unKeys();
      unClock();
      unPatch();
      unErr();
      unDrop();
    });
  });
  const importPaths = async (paths: string[], position?: { x: number; y: number }): Promise<void> => {
    if (!paths.length) return;
    if (!project.open) await newProject();
    const assets = await A.importMedia(paths);
    if (!assets.length) return;
    // If dropped over the timeline canvas, insert directly at that spot.
    if (position) {
      const dpr = window.devicePixelRatio || 1;
      const cssX = position.x / dpr;
      const cssY = position.y / dpr;
      const el = document.querySelector('.tl-body');
      if (el) {
        const r = el.getBoundingClientRect();
        // Tauri reports physical coords on X11/Wayland; check both physical-divided and raw.
        const hit =
          cssX >= r.left && cssX <= r.right && cssY >= r.top && cssY <= r.bottom
            ? { x: cssX, y: cssY }
            : position.x >= r.left && position.x <= r.right && position.y >= r.top && position.y <= r.bottom
              ? { x: position.x, y: position.y }
              : null;
        if (hit) {
          window.dispatchEvent(new CustomEvent('flickline:native-file-drop', { detail: { assets, ...hit } }));
          return;
        }
      }
    }
    setUi('leftTab', 'import');
  };
  const onDrop = async (e: DragEvent): Promise<void> => {
    e.preventDefault();
    setDragging(false);
    const files = Array.from(e.dataTransfer?.files ?? []);
    if (!files.length) return;
    if (!project.open) await newProject();
    await A.importMedia(files);
    setUi('leftTab', 'import');
  };
  return (
    <div
      onDragOver={(e) => {
        if (e.dataTransfer?.types.includes('Files')) {
          e.preventDefault();
          setDragging(true);
        }
      }}
      onDragLeave={(e) => e.relatedTarget === null && setDragging(false)}
      onDrop={(e) => void onDrop(e)}
    >
      <Switch>
        <Match when={ui.view === 'home'}>
          <HomeScreen />
        </Match>
        <Match when={ui.view === 'editor' && project.open}>
          <Editor />
        </Match>
      </Switch>
      <Show when={dragging()}>
        <div class="drop-overlay">Drop media to import</div>
      </Show>
      <PromptHost />
      <Show when={ui.toast}>{(t) => <div class={`toast ${t().kind}`}>{t().text}</div>}</Show>
    </div>
  );
}
