import { Match, Show, Switch, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { api } from '../core/ipc';
import type { AspectPreset } from '../core/ipc/model';
import * as A from '../core/actions';
import { closeMirror, loadSnapshot, project } from '../core/store/project';
import { setUi, toast, ui } from '../core/store/ui';
import { onClockSync } from '../core/store/playback';
import { baseName } from '../core/util';
import { installJobTracking } from '../core/store/jobs';
import { registerAllCommands } from '../core/commands/defs';
import { installKeyHandler, setKeymapOverrides } from '../core/commands/registry';
import type { Context } from '../core/commands/keymap';
import { HomeScreen } from '../features/home/HomeScreen';
import { Editor } from './Editor';
import { Dialogs } from '../features/Dialogs';
import { PromptHost, promptOpen } from '../components/Prompt';
import { scheduleStartupUpdateCheck } from '../core/updater';

export interface ProjectPreset {
  name?: string;
  width: number;
  height: number;
  aspect: AspectPreset;
}

export async function openProject(id: string): Promise<void> {
  try {
    const p = await api().openProject(id);
    loadSnapshot(p);
    setUi({
      view: 'editor',
      selection: [],
      mediaSelection: [],
      sourcePreviewId: null,
      multicamView: false,
      scrollX: 0,
    });
  } catch (e) {
    toast(String(e), 'error');
  }
}

export async function newProject(preset?: ProjectPreset): Promise<void> {
  try {
    const n = (await api().listProjects()).length + 1;
    const p = await api().createProject(preset?.name ?? `Project ${n}`);
    await openProject(p.id);
    if (preset && project.settings) {
      await A.run({
        type: 'setProjectSettings',
        settings: {
          ...project.settings,
          canvas: { width: preset.width, height: preset.height, preset: preset.aspect },
        },
      });
    }
  } catch (e) {
    toast(String(e), 'error');
  }
}

export async function newProjectFromPicker(): Promise<void> {
  try {
    const picked = await api().pickAndImport();
    // If already in editor, just add media; from home, create a project first.
    if (!picked.length) return;
    if (!project.open) {
      const first = picked[0];
      const baseName = first?.name.replace(/\.[^.]+$/, '') || 'New project';
      const p = await api().createProject(baseName);
      await openProject(p.id);
    }
  } catch (e) {
    toast(String(e), 'error');
  }
}

let goingHome = false;

export async function goHome(): Promise<void> {
  if (goingHome) return;
  goingHome = true;
  try {
    if (project.open) await api().closeProject();
    closeMirror();
    setUi({
      view: 'home',
      dialog: null,
      sourcePreviewId: null,
      multicamView: false,
      selection: [],
      mediaSelection: [],
    });
  } catch (e) {
    toast(String(e), 'error');
  } finally {
    goingHome = false;
  }
}

export function App(): JSX.Element {
  const [dragging, setDragging] = createSignal(false);
  onMount(() => {
    onCleanup(installJobTracking());
    onCleanup(scheduleStartupUpdateCheck());
    registerAllCommands({
      newProject: () => void newProject(),
      goHome: () => void goHome(),
      quit: () => {
        if (ui.view === 'editor') void goHome();
        else api().window.close();
      },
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
          multicam: JSON.parse(JSON.stringify(project.multicam)) as unknown,
          txnOpen: A.txnIsOpen(),
        }),
      };
    }
    const unClock = api().onClock(onClockSync);
    const unPatch = api().onProjectPatch(A.applyExternalPatch);
    const unErr = api().onErrorToast((msg) => toast(msg, 'error'));
    const unHome = api().onReturnHome(() => void goHome());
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
      unHome();
      unDrop();
    });
  });
  const importPaths = async (paths: string[], position?: { x: number; y: number }): Promise<void> => {
    if (!paths.length) return;
    const fromHome = !project.open;
    if (fromHome) {
      const first = paths[0] ?? '';
      const rawName = baseName(first) || 'New project';
      const projName = rawName.replace(/\.[^.]+$/, '') || 'New project';
      const p = await api().createProject(projName);
      await openProject(p.id);
    }
    const assets = await A.importMedia(paths);
    if (!assets.length) return;
    if (fromHome) {
      for (const a of assets) await A.addMedia(a);
      setUi('leftTab', 'import');
      return;
    }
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
    const fromHome = !project.open;
    if (fromHome) {
      const projName = files[0]?.name.replace(/\.[^.]+$/, '') || 'New project';
      const p = await api().createProject(projName);
      await openProject(p.id);
    }
    const assets = await A.importMedia(files);
    if (fromHome) {
      for (const a of assets) await A.addMedia(a);
    }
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
      <Show when={ui.dialog}>
        <Dialogs />
      </Show>
      <Show when={dragging()}>
        <div class="drop-overlay">Drop media to start editing</div>
      </Show>
      <PromptHost />
      <Show when={ui.toast}>{(t) => <div class={`toast ${t().kind}`}>{t().text}</div>}</Show>
    </div>
  );
}
