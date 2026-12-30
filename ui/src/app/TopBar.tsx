import { Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../components/Icon';
import { Menu, type MenuItem } from '../components/Controls';
import { api } from '../core/ipc';
import type { AutosaveStatus } from '../core/ipc/backend';
import { project } from '../core/store/project';
import { exportJobs, openJobs, runningJob, showExports } from '../core/store/exports';
import { askText } from '../components/Prompt';
import '../features/export/export.css';
import { LAYOUTS, setUi, toast, ui, type LayoutPreset } from '../core/store/ui';
import { library } from '../core/library';
import { applyLayout, applyWorkspace, removeWorkspace } from '../core/workspaces';
import { runCommand, shortcutLabel } from '../core/commands/registry';
import { run } from '../core/actions';
import { t, tMessage } from '../core/i18n';
import { goHome, openTutorial } from './App';
import { setThemePref, theme, themePref, toggleTheme, type ThemePref } from '../core/theme';
import { checkForUpdates, hasAvailableUpdate, latestUpdateInfo } from '../core/updater';

async function saveTemplate(): Promise<void> {
  const name = (await askText(t('Save as template'), project.name, { label: t('Name'), ok: t('Save') }))?.trim();
  if (!name || !project.id) return;
  try {
    await api().saveProject();
    await api().saveTemplate(project.id, name);
    toast(t('“{name}” is now under New project', { name }));
  } catch (e) {
    toast(String(e), 'error');
  }
}

/** Progress of the running export; opens the queue. */
function ExportPill(): JSX.Element {
  const busy = (): boolean => openJobs().length > 0;
  return (
    <Show when={busy() || exportJobs().some((j) => j.state === 'paused')}>
      <button class="export-pill" title={t('Export queue')} onClick={showExports}>
        <Show when={runningJob()} fallback={busy() ? t('Export is waiting') : t('Export is paused')}>
          {(j) => (
            <>
              <span class="progress">
                <div style={{ width: `${j().progress.percent}%` }} />
              </span>
              <span class="mono">{j().progress.percent.toFixed(0)}%</span>
            </>
          )}
        </Show>
      </button>
    </Show>
  );
}

const cmd = (label: string, id: string, extra: Partial<MenuItem> = {}): MenuItem => ({
  label,
  shortcut: shortcutLabel(id),
  action: () => void runCommand(id),
  ...extra,
});

export function TopBar(props: { home?: boolean }): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [status, setStatus] = createSignal<AutosaveStatus | null>(null);
  const [renaming, setRenaming] = createSignal(false);
  onMount(() => onCleanup(api().onAutosave(setStatus)));
  const mainMenu = (): MenuItem[] => [
    {
      label: t('File'),
      submenu: [
        cmd(t('New project'), 'file.new'),
        cmd(t('Import media…'), 'file.import'),
        cmd(t('Save'), 'file.save'),
        cmd(t('Export…'), 'file.export'),
        cmd(t('Export queue'), 'file.exports'),
        cmd(t('Save frame as a picture…'), 'file.still'),
        cmd(t('Copy frame'), 'file.copyFrame'),
        { separator: true },
        { label: t('Project settings…'), action: () => setUi('dialog', 'projectSettings') },
        { label: t('Project notes…'), action: () => setUi('dialog', 'notes') },
        { label: t('Save as template…'), action: () => void saveTemplate() },
        { label: t('Package project…'), action: () => setUi('dialog', 'package') },
        { label: t('Export timeline for another editor…'), action: () => setUi('dialog', 'timeline') },
        { separator: true },
        cmd(t('Back to home'), 'app.home'),
        cmd(t('Quit'), 'app.quit'),
      ],
    },
    {
      label: t('Edit'),
      submenu: [
        cmd(project.undoLabel ? t('Undo {what}', { what: tMessage(project.undoLabel) }) : t('Undo'), 'edit.undo', {
          disabled: !project.undoLabel,
        }),
        cmd(project.redoLabel ? t('Redo {what}', { what: tMessage(project.redoLabel) }) : t('Redo'), 'edit.redo', {
          disabled: !project.redoLabel,
        }),
        { separator: true },
        cmd(t('Cut'), 'edit.cut'),
        cmd(t('Copy'), 'edit.copy'),
        cmd(t('Paste'), 'edit.paste'),
        cmd(t('Delete'), 'clip.delete'),
        cmd(t('Select all'), 'edit.selectAll'),
      ],
    },
    {
      label: t('View'),
      submenu: [
        { label: t('Layouts'), submenu: layoutItems() },
        { label: t('Theme'), submenu: themeItems() },
        cmd(t('Zoom in'), 'timeline.zoomIn'),
        cmd(t('Zoom out'), 'timeline.zoomOut'),
        cmd(t('Fit timeline'), 'timeline.fit'),
        { label: t('Show safe zones'), checked: ui.safeZones, action: () => setUi('safeZones', !ui.safeZones) },
        cmd(t('Keyframe graph'), 'keyframe.panel', { checked: ui.keyframePanel }),
        cmd(t('Mixer'), 'view.mixer', { checked: ui.dock === 'mixer' }),
        cmd(t('Scopes'), 'view.scopes', { checked: ui.dock === 'scopes' }),
        cmd(t('Edit history'), 'view.history', { checked: ui.dock === 'history' }),
        cmd(t('Player in a window of its own'), 'view.playerWindow'),
        cmd(t('Performance overlay'), 'debug.overlay', { checked: ui.debugOverlay }),
      ],
    },
    cmd(t('Command palette…'), 'app.palette'),
    cmd(t('Settings…'), 'app.settings'),
    {
      label: t('Help'),
      submenu: [
        cmd(t('Shortcuts'), 'app.shortcuts'),
        { label: t('Check for updates…'), action: () => void checkForUpdates({ silent: false }) },
        { label: t('Take the tour'), disabled: !project.open, action: () => setUi({ tour: 0, dialog: null }) },
        { label: t('Open the tutorial project'), action: () => void openTutorial() },
        { label: t('Diagnostics…'), action: () => setUi('dialog', 'diagnostics') },
        { label: t('About Flickline'), action: () => setUi('dialog', 'about') },
      ],
    },
  ];
  const themeItems = (): MenuItem[] =>
    (['system', 'dark', 'light'] as ThemePref[]).map((p) => ({
      label: { system: t('Match system'), dark: t('Dark'), light: t('Light') }[p],
      checked: themePref() === p,
      action: () => setThemePref(p),
    }));
  const themeButton = (): JSX.Element => (
    <button
      class="icon-btn"
      title={theme() === 'dark' ? t('Switch to light theme') : t('Switch to dark theme')}
      aria-label={t('Toggle theme')}
      onClick={toggleTheme}
    >
      <Icon name={theme() === 'dark' ? 'Sun' : 'Moon'} size={15} />
    </button>
  );
  const layoutItems = (): MenuItem[] => [
    ...(Object.keys(LAYOUTS) as LayoutPreset[]).map((l) => ({
      label: {
        default: t('Default'),
        media: t('Media focused'),
        player: t('Player focused'),
        inspector: t('Inspector focused'),
        vertical: t('Vertical video'),
      }[l],
      checked: ui.layout === l,
      action: () => applyLayout(l),
    })),
    ...(library.workspaces.length ? [{ separator: true }] : []),
    ...library.workspaces.map((w) => ({ label: w.name, action: () => applyWorkspace(w) })),
    { separator: true },
    cmd(t('Save workspace…'), 'view.saveWorkspace'),
    {
      label: t('Remove workspace'),
      disabled: !library.workspaces.length,
      submenu: library.workspaces.map((w) => ({ label: w.name, action: () => removeWorkspace(w.id) })),
    },
  ];
  const open = (e: MouseEvent, items: MenuItem[]): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({ x: r.left, y: r.bottom + 4, items });
  };
  const savedAt = (): string => {
    const s = status();
    if (!s) return '';
    return new Date(s.at).toLocaleTimeString([], { hour12: false });
  };
  const onCloseClick = (): void => {
    if (props.home) api().window.close();
    else void goHome();
  };
  return (
    <div
      class="topbar"
      data-tauri-drag-region
      onDblClick={(e) => e.target === e.currentTarget && api().window.toggleMaximize()}
    >
      <Show
        when={!props.home}
        fallback={
          <div class="brand">
            <img class="logo" src="/icon.png" alt="" />
            Flickline
          </div>
        }
      >
        <button class="brand brand-btn" title={t('Back to projects')} onClick={() => void goHome()}>
          <img class="logo" src="/icon.png" alt="" />
          Flickline
        </button>
      </Show>
      <Show when={!props.home}>
        <button class="menu-btn" onClick={(e) => open(e, mainMenu())}>
          {t('Menu')} <Icon name="ChevronDown" size={13} />
        </button>
        <span class="autosave">
          <Show when={status()?.state === 'saving'}>{t('Saving…')}</Show>
          <Show when={status()?.state === 'saved'}>
            <Icon name="CircleCheck" size={14} class="ok" /> {t('Auto saved: {time}', { time: savedAt() })}
          </Show>
          <Show when={status()?.state === 'failed'}>
            <span class="fail" title={status()?.message}>
              ⚠ {t('Save failed')}
            </span>
          </Show>
        </span>
        <div class="pname">
          <Show
            when={renaming()}
            fallback={
              <span title={t('Click to rename')} onClick={() => setRenaming(true)} style={{ cursor: 'text' }}>
                {project.name}
              </span>
            }
          >
            <input
              ref={(el) => setTimeout(() => el.select(), 0)}
              value={project.name}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === 'Enter') e.currentTarget.blur();
                if (e.key === 'Escape') setRenaming(false);
              }}
              onBlur={(e) => {
                const v = e.currentTarget.value.trim();
                setRenaming(false);
                if (v && v !== project.name) void run({ type: 'renameProject', name: v });
              }}
            />
          </Show>
        </div>
      </Show>
      <div class="right">
        <ExportPill />
        <Show when={hasAvailableUpdate()}>
          <button
            class="update-pill"
            title={t('Flickline v{latestVersion} is available', {
              latestVersion: latestUpdateInfo()?.latestVersion ?? '',
            })}
            onClick={() => setUi('dialog', 'update')}
          >
            <Icon name="Download" size={12} />
            {t('Update v')}
            {latestUpdateInfo()?.latestVersion}
          </button>
        </Show>
        <Show
          when={!props.home}
          fallback={
            <>
              {themeButton()}
              <button
                class="icon-btn"
                title={t('Shortcuts')}
                aria-label={t('Shortcuts')}
                onClick={() => setUi('dialog', 'shortcuts')}
              >
                <Icon name="Keyboard" size={15} />
              </button>
              <button
                class="icon-btn"
                title={t('Settings')}
                aria-label={t('Settings')}
                onClick={() => setUi('dialog', 'settings')}
              >
                <Icon name="Settings" size={15} />
              </button>
            </>
          }
        >
          {themeButton()}
          <button class="icon-btn" title={t('Layout')} aria-label={t('Layout')} onClick={(e) => open(e, layoutItems())}>
            <Icon name="LayoutDashboard" size={15} />
          </button>
          <button
            class="icon-btn"
            title={t('Shortcuts')}
            aria-label={t('Shortcuts')}
            onClick={() => setUi('dialog', 'shortcuts')}
          >
            <Icon name="Keyboard" size={15} />
          </button>
          <button
            class="btn primary"
            data-tour="export"
            title={`${t('Export')} (${shortcutLabel('file.export')})`}
            onClick={() => void runCommand('file.export')}
          >
            <Icon name="Upload" size={14} /> {t('Export')}
          </button>
        </Show>
        <div class="winctl">
          <button aria-label={t('Minimize')} title={t('Minimize')} onClick={() => api().window.minimize()}>
            <Icon name="Minus" size={14} />
          </button>
          <button aria-label={t('Maximize')} title={t('Maximize')} onClick={() => api().window.toggleMaximize()}>
            <Icon name="Square" size={12} />
          </button>
          <button
            class="close"
            aria-label={props.home ? t('Exit Flickline') : t('Close project')}
            title={props.home ? t('Exit Flickline') : t('Return to projects')}
            onClick={onCloseClick}
          >
            <Icon name="X" size={14} />
          </button>
        </div>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
