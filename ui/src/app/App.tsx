import { projectToReopen, rememberLanguage, restartInLanguage } from '../core/language';
import { Match, Show, Switch, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { api } from '../core/ipc';
import type { AspectPreset, Clip } from '../core/ipc/model';
import { loadFonts, missingFonts } from '../core/fonts';
import * as A from '../core/actions';
import { CAPTION_FILE, importCaptionFile } from '../core/captions';
import { dropAt } from '../core/dnd';
import { loadEditingPrefs } from '../core/editingPrefs';
import { flushLibrary, loadLibrary } from '../core/library';
import { finishLive, liveIsOpen, livePreview, resetLive } from '../core/live';
import { closeMirror, loadSnapshot, project } from '../core/store/project';
import { setUi, toast, ui } from '../core/store/ui';
import { onClockSync, playhead, skim } from '../core/store/playback';
import { baseName, isAbsolutePath } from '../core/util';
import { activeContexts } from '../core/commands/contexts';
import { installJobTracking } from '../core/store/jobs';
import { registerAllCommands } from '../core/commands/defs';
import { installKeyHandler, runCommand, setKeymapOverrides } from '../core/commands/registry';
import { HomeScreen } from '../features/home/HomeScreen';
import { Editor } from './Editor';
import { Dialogs } from '../features/Dialogs';
import { AttributesDialog } from '../features/AttributesDialog';
import { loadTimelineView } from '../features/timeline/Toolbar';
import { JobNotes } from '../features/JobNotes';
import { installExports } from '../core/store/exports';
import { installRendered } from '../core/rendered';
import { initScale, uiScale } from '../core/scale';
import { installTips } from '../core/tips';
import { fillTutorial } from '../core/tutorial';
import { Tour, offerTour } from '../features/Tour';
import { Icon } from '../components/Icon';
import { PromptHost, askConfirm } from '../components/Prompt';
import { ignoreSecondClick } from '../core/secondClick';
import { t } from '../core/i18n';
import { scheduleStartupUpdateCheck } from '../core/updater';

export interface ProjectPreset {
  name?: string;
  width: number;
  height: number;
  aspect: AspectPreset;
}

let opening = false;

export async function openProject(id: string): Promise<void> {
  if (opening) return;
  opening = true;
  ignoreSecondClick();
  try {
    const p = await api().openProject(id);
    resetLive();
    loadSnapshot(p);
    setUi({
      view: 'editor',
      selection: [],
      mediaSelection: [],
      sourcePreviewId: null,
      multicamView: false,
      scrollX: 0,
    });
    // The tests drive the browser build.
    if (api().kind === 'tauri' && !import.meta.env.VITE_BENCH) offerTour();
    void loadFonts().then(() => {
      const lost = missingFonts();
      if (lost.length && project.id === p.id)
        toast(t('Not installed: {join}. Select a text to choose another font.', { join: lost.join(', ') }), 'error');
    });
  } catch (e) {
    toast(String(e), 'error');
  } finally {
    opening = false;
  }
}

/** The first “Project N” that no project has. */
export function freeName(taken: string[]): string {
  let n = 1;
  while (taken.includes(t('Project {n}', { n }))) n++;
  return t('Project {n}', { n });
}

export async function newProject(preset?: ProjectPreset): Promise<void> {
  try {
    const p = await api().createProject(preset?.name ?? freeName((await api().listProjects()).map((x) => x.name)));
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
      const baseName = first?.name.replace(/\.[^.]+$/, '') || t('New project');
      const p = await api().createProject(baseName);
      await openProject(p.id);
    }
  } catch (e) {
    toast(String(e), 'error');
  }
}

/** Makes a project that explains the program and opens it. */
export async function openTutorial(): Promise<void> {
  try {
    if (project.open) await goHome();
    const taken = (await api().listProjects()).map((p) => p.name);
    let name = t('Tutorial');
    for (let n = 2; taken.includes(name); n++) name = t('Tutorial {n}', { n });
    const p = await api().createProject(name);
    await openProject(p.id);
    await fillTutorial();
    setUi('selection', []);
    A.zoomFit();
    A.seek(0);
  } catch (e) {
    toast(String(e), 'error');
  }
}

let goingHome = false;

export async function goHome(): Promise<void> {
  if (goingHome) return;
  goingHome = true;
  try {
    await finishLive();
    await A.settled();
    if (project.open) await api().closeProject();
    closeMirror();
    setUi({
      view: 'home',
      dialog: null,
      sourcePreviewId: null,
      multicamView: false,
      compare: null,
      selection: [],
      mediaSelection: [],
    });
  } catch (e) {
    toast(String(e), 'error');
  } finally {
    goingHome = false;
  }
}

/** Placement of every clip, a running gesture included (test probe). */
function shownNow(): Record<string, unknown> {
  const v = livePreview();
  const out: Record<string, unknown> = {};
  const put = (c: Clip, track: string, start: number, length: number): void => {
    out[c.id] = [track, start, length, c.kind.type === 'media' ? c.kind.sourceIn : 0];
  };
  for (const c of Object.values(project.clips)) if (!v?.removed.has(c.id)) put(c, c.trackId, c.start, c.duration);
  for (const p of v?.placements.values() ?? []) {
    const c = v?.changed.get(p.id) ?? project.clips[p.id];
    if (c) put(c, p.track, p.start, p.duration);
  }
  for (const c of v?.changed.values() ?? []) {
    const old = project.clips[c.id];
    if (old && !v?.placements.has(c.id)) put(c, old.trackId, old.start, old.duration);
  }
  return out;
}

export function App(): JSX.Element {
  const [dragging, setDragging] = createSignal(false);
  const [safe, setSafe] = createSignal(false);
  onMount(() => {
    onCleanup(installJobTracking());
    onCleanup(installExports());
    onCleanup(installRendered());
    onCleanup(installTips());
    initScale();
    void api()
      .safeMode()
      .then(setSafe)
      .catch(() => undefined);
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
          .then(() => toast(t('Saved'))),
    });
    void api().getKeymap().then(setKeymapOverrides);
    void loadEditingPrefs();
    void loadLibrary().then(loadTimelineView);
    void api()
      .getSettings()
      .then((s) => {
        setUi('quality', s.performance.previewQuality);
        // The settings file decides; this page may have started in another language.
        if (rememberLanguage(s.general.language)) return restartInLanguage();
        const id = projectToReopen();
        if (id) return openProject(id);
      })
      .catch(() => undefined);
    window.addEventListener('pagehide', () => void flushLibrary());
    const unKeys = installKeyHandler(activeContexts);
    // Headless harness hook (scripts/bench-timeline.py), mock/dev builds only.
    if (api().kind === 'mock') {
      const w = window as unknown as { __flicklineBench?: Record<string, unknown> };
      w.__flicklineBench = {
        ...w.__flicklineBench,
        command: runCommand,
        openProject,
        openTutorial,
        run: A.run,
        setUi,
        // Read-only state probe for UI harness assertions.
        state: () => ({
          clips: JSON.parse(JSON.stringify(project.clips)) as unknown,
          selection: [...ui.selection],
          tracks: JSON.parse(JSON.stringify(project.trackOrder.map((id) => project.tracks[id]))) as unknown,
          markers: JSON.parse(JSON.stringify(project.markers)) as unknown,
          keys: JSON.parse(JSON.stringify(ui.selectedKeys)) as unknown,
          playhead: playhead(),
          skim: skim(),
          px: [ui.pxPerSec, ui.scrollX, ui.scrollY],
          /** Clips as the running gesture shows them: id → [track, start, duration, source in]. */
          shown: JSON.parse(JSON.stringify(shownNow())) as unknown,
          media: JSON.parse(JSON.stringify(project.media)) as unknown,
          scope: project.scope.map((x) => ({ ...x })),
          multicam: JSON.parse(JSON.stringify(project.multicam)) as unknown,
          txnOpen: liveIsOpen(),
        }),
      };
    }
    const unClock = api().onClock(onClockSync);
    const unPatch = api().onProjectPatch(A.applyExternalPatch);
    const unErr = api().onErrorToast((msg) => toast(msg, 'error'));
    const unHome = api().onReturnHome(() => void goHome());
    const unQuit = api().onConfirmQuit(() => {
      void askConfirm(
        t('Quit while exporting?'),
        t('The export stops. You can start it again the next time you open Flickline.'),
        {
          ok: t('Quit'),
          danger: true,
        },
      ).then((yes) => yes && api().quit());
    });
    // Files may have been moved, or a drive plugged in, while another window was in front.
    const look = (): void => {
      if (project.open)
        void api()
          .checkMedia()
          .catch(() => undefined);
    };
    window.addEventListener('focus', look);
    const unDrop = api().onFileDrop((e) => {
      if (e.kind === 'drop') {
        setDragging(false);
        // Only real files: an in-page drag that carried a URL must not be
        // "imported" (the native handler reports every URI list as a drop).
        void takeFiles(e.paths.filter(isAbsolutePath), e.position && cssPoint(e.position));
      } else setDragging(e.kind === 'enter');
    });
    onCleanup(() => {
      unKeys();
      unClock();
      unPatch();
      unErr();
      unHome();
      unQuit();
      window.removeEventListener('focus', look);
      unDrop();
    });
  });
  /** Files dropped on the window: media goes where it was dropped, captions onto the timeline. */
  const takeFiles = async (files: File[] | string[], point?: { x: number; y: number }): Promise<void> => {
    if (!files.length) return;
    const name = (f: File | string): string => (typeof f === 'string' ? baseName(f) : f.name);
    const fromHome = !project.open;
    if (fromHome) {
      const first = files[0];
      const title = first ? name(first).replace(/\.[^.]+$/, '') : '';
      const p = await api().createProject(title || t('New project'));
      await openProject(p.id);
    }
    const texts = files.filter((f) => CAPTION_FILE.test(name(f)));
    const media = files.filter((f) => !CAPTION_FILE.test(name(f))) as File[] | string[];
    const assets = media.length ? await A.importMedia(media) : [];
    if (assets.length) {
      const ids = assets.map((a) => a.id);
      const none = { ctrlKey: false, shiftKey: false, altKey: false };
      if (fromHome) await A.addMedia(assets);
      else if (point) dropAt({ kind: 'media', id: ids[0] ?? '', ids }, { clientX: point.x, clientY: point.y, ...none });
      setUi('leftTab', 'import');
    }
    for (const f of texts) await importCaptionFile(f);
  };
  /** Where a native drop happened, in CSS pixels: GTK reports those already, Windows device pixels. */
  const cssPoint = (p: { x: number; y: number }): { x: number; y: number } => {
    const k = navigator.userAgent.includes('Windows') ? window.devicePixelRatio || 1 : uiScale() / 100;
    return { x: p.x / k, y: p.y / k };
  };
  const onDrop = async (e: DragEvent): Promise<void> => {
    e.preventDefault();
    setDragging(false);
    await takeFiles(Array.from(e.dataTransfer?.files ?? []), { x: e.clientX, y: e.clientY });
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
        <div class="drop-overlay">{t('Drop media to start editing')}</div>
      </Show>
      <Show when={safe()}>
        <div class="safe-note" role="status">
          <span>
            <b>{t('Safe mode.')}</b>{' '}
            {t(
              'Flickline did not start properly the last two times, so it runs with standard settings and without the graphics driver. Playback is slower. The next start is normal again.',
            )}
          </span>
          <button class="btn" onClick={() => setUi('dialog', 'diagnostics')}>
            {t('Diagnostics…')}
          </button>
          <button class="btn" onClick={() => setUi('dialog', 'settings')}>
            {t('Settings…')}
          </button>
          <button class="icon-btn" aria-label={t('Close')} onClick={() => setSafe(false)}>
            <Icon name="X" size={14} />
          </button>
        </div>
      </Show>
      <Tour />
      <JobNotes />
      <AttributesDialog />
      <PromptHost />
      <div aria-live="polite" role="status">
        <Show when={ui.toast}>{(t) => <div class={`toast ${t().kind}`}>{t().text}</div>}</Show>
      </div>
    </div>
  );
}
