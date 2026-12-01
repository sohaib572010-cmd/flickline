import { Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../components/Icon';
import { Menu, type MenuItem } from '../components/Controls';
import { api } from '../core/ipc';
import type { AutosaveStatus } from '../core/ipc/backend';
import { project } from '../core/store/project';
import { LAYOUTS, setUi, ui, type LayoutPreset } from '../core/store/ui';
import { runCommand, shortcutLabel } from '../core/commands/registry';
import { run } from '../core/actions';
import { t } from '../core/i18n';
import { goHome } from './App';
import { setThemePref, theme, themePref, toggleTheme, type ThemePref } from '../core/theme';
import { checkForUpdates, hasAvailableUpdate, latestUpdateInfo } from '../core/updater';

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
      label: t('menu.file'),
      submenu: [
        cmd(t('file.new'), 'file.new'),
        cmd(t('file.import'), 'file.import'),
        cmd(t('file.save'), 'file.save'),
        cmd(t('file.export'), 'file.export'),
        { separator: true },
        cmd(t('file.home'), 'app.home'),
        cmd(t('file.quit'), 'app.quit'),
      ],
    },
    {
      label: t('menu.edit'),
      submenu: [
        cmd(project.undoLabel ? `Undo ${project.undoLabel}` : 'Undo', 'edit.undo', { disabled: !project.undoLabel }),
        cmd(project.redoLabel ? `Redo ${project.redoLabel}` : 'Redo', 'edit.redo', { disabled: !project.redoLabel }),
        { separator: true },
        cmd('Cut', 'edit.cut'),
        cmd('Copy', 'edit.copy'),
        cmd('Paste', 'edit.paste'),
        cmd('Delete', 'clip.delete'),
        cmd('Select all', 'edit.selectAll'),
      ],
    },
    {
      label: t('menu.view'),
      submenu: [
        { label: 'Layouts', submenu: layoutItems() },
        { label: 'Theme', submenu: themeItems() },
        cmd('Zoom in', 'timeline.zoomIn'),
        cmd('Zoom out', 'timeline.zoomOut'),
        cmd('Fit timeline', 'timeline.fit'),
        { label: 'Show safe zones', checked: ui.safeZones, action: () => setUi('safeZones', !ui.safeZones) },
        cmd('Keyframe graph', 'keyframe.panel', { checked: ui.keyframePanel }),
        cmd('Performance overlay', 'debug.overlay', { checked: ui.debugOverlay }),
      ],
    },
    cmd(t('menu.settings'), 'app.settings'),
    {
      label: t('menu.help'),
      submenu: [
        cmd(t('shortcuts'), 'app.shortcuts'),
        { label: 'Check for updates…', action: () => void checkForUpdates({ silent: false }) },
        { label: 'About Flickline', action: () => setUi('dialog', 'about') },
      ],
    },
  ];
  const themeItems = (): MenuItem[] =>
    (['system', 'dark', 'light'] as ThemePref[]).map((p) => ({
      label: { system: 'Match system', dark: 'Dark', light: 'Light' }[p],
      checked: themePref() === p,
      action: () => setThemePref(p),
    }));
  const themeButton = (): JSX.Element => (
    <button
      class="icon-btn"
      title={theme() === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
      aria-label="Toggle theme"
      onClick={toggleTheme}
    >
      <Icon name={theme() === 'dark' ? 'Sun' : 'Moon'} size={15} />
    </button>
  );
  const layoutItems = (): MenuItem[] =>
    (Object.keys(LAYOUTS) as LayoutPreset[]).map((l) => ({
      label: {
        default: 'Default',
        media: 'Media focused',
        player: 'Player focused',
        inspector: 'Inspector focused',
        vertical: 'Vertical video',
      }[l],
      checked: ui.layout === l,
      action: () => setUi({ layout: l, sizes: { ...LAYOUTS[l] } }),
    }));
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
            {t('app.name')}
          </div>
        }
      >
        <button class="brand brand-btn" title="Back to projects" onClick={() => void goHome()}>
          <img class="logo" src="/icon.png" alt="" />
          {t('app.name')}
        </button>
      </Show>
      <Show when={!props.home}>
        <button class="menu-btn" onClick={(e) => open(e, mainMenu())}>
          {t('menu')} <Icon name="ChevronDown" size={13} />
        </button>
        <span class="autosave">
          <Show when={status()?.state === 'saving'}>{t('autosave.saving')}</Show>
          <Show when={status()?.state === 'saved'}>
            <Icon name="CircleCheck" size={14} class="ok" /> {t('autosave.saved', { time: savedAt() })}
          </Show>
          <Show when={status()?.state === 'failed'}>
            <span class="fail" title={status()?.message}>
              ⚠ {t('autosave.failed')}
            </span>
          </Show>
        </span>
        <div class="pname">
          <Show
            when={renaming()}
            fallback={
              <span title="Click to rename" onClick={() => setRenaming(true)} style={{ cursor: 'text' }}>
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
        <Show when={hasAvailableUpdate()}>
          <button
            class="update-pill"
            title={`Flickline v${latestUpdateInfo()?.latestVersion ?? ''} is available`}
            onClick={() => setUi('dialog', 'update')}
          >
            <Icon name="Download" size={12} />
            Update v{latestUpdateInfo()?.latestVersion}
          </button>
        </Show>
        <Show
          when={!props.home}
          fallback={
            <>
              {themeButton()}
              <button
                class="icon-btn"
                title={t('shortcuts')}
                aria-label={t('shortcuts')}
                onClick={() => setUi('dialog', 'shortcuts')}
              >
                <Icon name="Keyboard" size={15} />
              </button>
              <button
                class="icon-btn"
                title="Settings"
                aria-label="Settings"
                onClick={() => setUi('dialog', 'settings')}
              >
                <Icon name="Settings" size={15} />
              </button>
            </>
          }
        >
          {themeButton()}
          <button class="icon-btn" title="Layout" aria-label="Layout" onClick={(e) => open(e, layoutItems())}>
            <Icon name="LayoutDashboard" size={15} />
          </button>
          <button
            class="icon-btn"
            title={t('shortcuts')}
            aria-label={t('shortcuts')}
            onClick={() => setUi('dialog', 'shortcuts')}
          >
            <Icon name="Keyboard" size={15} />
          </button>
          <button class="btn primary" onClick={() => setUi('dialog', 'export')}>
            <Icon name="Upload" size={14} /> {t('export')}
          </button>
        </Show>
        <div class="winctl">
          <button aria-label="Minimize" title="Minimize" onClick={() => api().window.minimize()}>
            <Icon name="Minus" size={14} />
          </button>
          <button aria-label="Maximize" title="Maximize" onClick={() => api().window.toggleMaximize()}>
            <Icon name="Square" size={12} />
          </button>
          <button
            class="close"
            aria-label={props.home ? 'Exit Flickline' : 'Close project'}
            title={props.home ? 'Exit Flickline' : 'Return to projects'}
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
