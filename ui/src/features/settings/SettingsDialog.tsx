import { rememberLanguage, restartInLanguage } from '../../core/language';
import { For, Show, createContext, createResource, createSignal, useContext, type JSX } from 'solid-js';
import { Dialog, Menu, Select, Tabs, Toggle } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { NumberField } from '../../components/NumberField';
import { overrides, setKeymapOverrides } from '../../core/commands/registry';
import { noteSettings } from '../../core/editingPrefs';
import { api } from '../../core/ipc';
import type { AppSettings } from '../../core/ipc/model';
import { setUi, toast } from '../../core/store/ui';
import { SCALES, setUiScale, uiScale } from '../../core/scale';
import { setThemePref, themePref, type ThemePref } from '../../core/theme';
import { t } from '../../core/i18n';
import { appVersion, checkForUpdates, isCheckingForUpdates } from '../../core/updater';

const Query = createContext<() => string>(() => '');

/** One setting. While searching, only the rows that match are there. */
function Row(props: { label: string; hint?: string; children: JSX.Element }): JSX.Element {
  const query = useContext(Query);
  const shown = (): boolean => `${props.label} ${props.hint ?? ''}`.toLowerCase().includes(query());
  return (
    <Show when={shown()}>
      <div class="frow">
        <span>
          {props.label}
          <Show when={props.hint}>
            <small class="muted setting-hint">{props.hint}</small>
          </Show>
        </span>
        <div>{props.children}</div>
      </div>
    </Show>
  );
}

const DEFAULTS: AppSettings = {
  general: { projectsRoot: null, autosaveSeconds: 2, language: 'system', checkUpdates: true },
  performance: {
    gpuAdapter: 'auto',
    hwDecode: true,
    hwEncode: true,
    previewQuality: 'full',
    proxyThresholdHeight: 2160,
    cacheDir: null,
    cacheLimitMb: 10240,
    gpuCacheMb: 1024,
    cpuCacheMb: 1536,
    compatibilityRendering: false,
  },
  audio: { outputDevice: null, inputDevice: null, scrubAudio: true, recordOffsetMs: 0 },
  editing: { imageDurationMs: 5000, transitionDurationMs: 500, snapThresholdPx: 8 },
};

type Page = keyof AppSettings;
const PAGES: { id: Page; label: string }[] = [
  { id: 'general', label: t('General') },
  { id: 'performance', label: t('Performance') },
  { id: 'audio', label: t('Audio') },
  { id: 'editing', label: t('Editing') },
];

/** Settings and shortcuts of a file, or null if it is something else. */
export function readSettingsFile(text: string): { settings: AppSettings; keymap: Record<string, string[]> } | null {
  try {
    const x = JSON.parse(text) as { flickline?: string; settings?: Partial<AppSettings>; keymap?: unknown };
    if (x.flickline !== 'settings' || !x.settings) return null;
    const page = <P extends Page>(p: P): AppSettings[P] => {
      const out = { ...DEFAULTS[p] } as Record<string, unknown>;
      for (const [k, v] of Object.entries(x.settings?.[p] ?? {})) {
        const d = out[k];
        // Values of the wrong type are left out.
        if (k in out && (d === null ? v === null || typeof v === 'string' : typeof v === typeof d)) out[k] = v;
      }
      return out as unknown as AppSettings[P];
    };
    const keymap = Object.fromEntries(
      Object.entries((x.keymap ?? {}) as Record<string, unknown>).filter(
        (e): e is [string, string[]] => Array.isArray(e[1]) && e[1].every((c) => typeof c === 'string'),
      ),
    );
    return {
      settings: {
        general: page('general'),
        performance: page('performance'),
        audio: page('audio'),
        editing: page('editing'),
      },
      keymap,
    };
  } catch {
    return null;
  }
}

export function SettingsDialog(props: { onClose: () => void }): JSX.Element {
  const [tab, setTab] = createSignal<Page>('general');
  const [query, setQuery] = createSignal('');
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const [s, { mutate }] = createResource(() => api().getSettings());
  const [folders] = createResource(() =>
    api()
      .appPaths()
      .catch(() => null),
  );
  const [adapters] = createResource(() =>
    api()
      .listAdapters()
      .catch((): string[] => []),
  );
  const [outDevices] = createResource(() => api().listAudioDevices());
  const [inDevices] = createResource(() => api().listInputDevices());
  const [cacheBytes, { refetch: refetchCache }] = createResource(() => api().cacheSizeBytes());
  const [clearing, setClearing] = createSignal(false);
  const upd = <P extends Page>(page: P, patch: Partial<AppSettings[P]>): void => {
    const cur = s();
    if (cur) mutate({ ...cur, [page]: { ...cur[page], ...patch } });
  };
  const store = async (cur: AppSettings): Promise<void> => {
    await api().setSettings(cur);
    noteSettings(cur);
    setUi('quality', cur.performance.previewQuality);
    await api().setAudioDevice(cur.audio.outputDevice ?? null);
    if (rememberLanguage(cur.general.language)) await restartInLanguage();
  };
  const save = async (): Promise<void> => {
    const cur = s();
    try {
      if (cur) await store(cur);
      toast(t('Settings saved'));
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const clearCache = async (): Promise<void> => {
    setClearing(true);
    try {
      const freed = await api().clearCache();
      await refetchCache();
      toast(t('Cleared {freed} MB of cache', { freed: (freed / 1e6).toFixed(1) }));
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setClearing(false);
    }
  };
  const saveFile = async (): Promise<void> => {
    const text = JSON.stringify({ flickline: 'settings', settings: s(), keymap: overrides() }, null, 2);
    try {
      const path = await api().saveText(t('Save settings to a file'), 'flickline-settings.json', text);
      if (path) toast(t('Settings and shortcuts were saved'));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const loadFile = async (): Promise<void> => {
    try {
      const text = await api().openText(t('Load settings from a file'), ['json']);
      if (text === null) return;
      const got = readSettingsFile(text);
      if (!got) {
        toast(t('This file holds no Flickline settings'), 'error');
        return;
      }
      mutate(got.settings);
      setKeymapOverrides(got.keymap);
      await api().setKeymap(got.keymap);
      await store(got.settings);
      toast(t('Settings and shortcuts were loaded'));
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const General = (p: { cfg: AppSettings['general'] }): JSX.Element => (
    <>
      <Row label={t('Interface size')} hint={t('Applied at once.')}>
        <Select
          aria-label={t('Interface size')}
          value={uiScale()}
          options={SCALES.map((v): { value: number; label: string } => ({ value: v, label: `${v} %` }))}
          onChange={setUiScale}
        />
      </Row>
      <Row label={t('Projects folder')} hint={t('Used after a restart. Projects stay in the folder they are in.')}>
        <div class="export-pair">
          <input
            class="field"
            aria-label={t('Projects folder')}
            dir="ltr"
            value={p.cfg.projectsRoot ?? folders()?.projects ?? ''}
            onChange={(e) => upd('general', { projectsRoot: e.currentTarget.value.trim() || null })}
          />
          <button
            class="icon-btn"
            title={t('Choose folder')}
            aria-label={t('Choose projects folder')}
            onClick={() =>
              void api()
                .pickFolder(t('Choose projects folder'))
                .then((f) => f && upd('general', { projectsRoot: f }))
            }
          >
            <Icon name="FolderOpen" size={15} />
          </button>
        </div>
      </Row>
      <Row label={t('Save after')}>
        <NumberField
          aria-label={t('Save after')}
          value={p.cfg.autosaveSeconds}
          min={1}
          max={60}
          decimals={0}
          unit="s"
          onInput={(v) => upd('general', { autosaveSeconds: v })}
        />
      </Row>
      <Row label={t('Language')} hint={t('The window reloads in the new language.')}>
        <Select
          aria-label={t('Language')}
          value={p.cfg.language}
          options={[
            { value: 'system', label: t('Match system') },
            { value: 'en', label: 'English' },
            { value: 'ar', label: 'العربية' },
          ]}
          onChange={(v) => upd('general', { language: v })}
        />
      </Row>
      <Row label={t('Theme')}>
        <Select<ThemePref>
          aria-label={t('Theme')}
          value={themePref()}
          options={[
            { value: 'system', label: t('Match system') },
            { value: 'dark', label: t('Dark') },
            { value: 'light', label: t('Light') },
          ]}
          onChange={setThemePref}
        />
      </Row>
      <Row label={t('Check for updates on startup')}>
        <Toggle
          aria-label={t('Check for updates on startup')}
          value={p.cfg.checkUpdates}
          onChange={(v) => upd('general', { checkUpdates: v })}
        />
      </Row>
      <Row label={t('Version')}>
        <div class="setting-line">
          <span class="muted mono">v{appVersion()}</span>
          <button class="btn" disabled={isCheckingForUpdates()} onClick={() => void checkForUpdates({ silent: false })}>
            {isCheckingForUpdates() ? t('Checking…') : t('Check for updates')}
          </button>
        </div>
      </Row>
    </>
  );

  const Performance = (p: { cfg: AppSettings['performance'] }): JSX.Element => (
    <>
      <Row label={t('Graphics card')} hint={t('Used after a restart.')}>
        <Select
          aria-label={t('Graphics card')}
          value={p.cfg.gpuAdapter}
          options={[
            { value: 'auto', label: t('Automatic (fastest)') },
            { value: 'low-power', label: t('Low power') },
            ...[
              ...new Set([
                ...(adapters() ?? []),
                ...(['auto', 'low-power'].includes(p.cfg.gpuAdapter) ? [] : [p.cfg.gpuAdapter]),
              ]),
            ].map((a) => ({ value: a, label: a })),
          ]}
          onChange={(v) => upd('performance', { gpuAdapter: v })}
        />
      </Row>
      <Row label={t('Decode video on the graphics card')}>
        <Toggle
          aria-label={t('Decode video on the graphics card')}
          value={p.cfg.hwDecode}
          onChange={(v) => upd('performance', { hwDecode: v })}
        />
      </Row>
      <Row label={t('Encode exports on the graphics card')} hint={t('Faster, a little larger at the same quality.')}>
        <Toggle
          aria-label={t('Encode exports on the graphics card')}
          value={p.cfg.hwEncode}
          onChange={(v) => upd('performance', { hwEncode: v })}
        />
      </Row>
      <Row label={t('Preview quality')}>
        <Select
          aria-label={t('Preview quality')}
          value={p.cfg.previewQuality}
          options={[
            { value: 'full', label: t('Full') },
            { value: 'half', label: t('Half') },
            { value: 'quarter', label: t('Quarter') },
          ]}
          onChange={(v) => upd('performance', { previewQuality: v })}
        />
      </Row>
      <Row label={t('Make proxies for videos from')} hint={t('Applies to projects with automatic proxies.')}>
        <Select
          aria-label={t('Make proxies for videos from')}
          value={String(p.cfg.proxyThresholdHeight)}
          options={[
            ...(['0', '1080', '1440', '2160'].includes(String(p.cfg.proxyThresholdHeight))
              ? []
              : [
                  {
                    value: String(p.cfg.proxyThresholdHeight),
                    label: t('{n} lines', { n: p.cfg.proxyThresholdHeight }),
                  },
                ]),
            { value: '1080', label: '1080p' },
            { value: '1440', label: '1440p' },
            { value: '2160', label: '4K' },
            { value: '0', label: t('Never') },
          ]}
          onChange={(v) => upd('performance', { proxyThresholdHeight: Number(v) })}
        />
      </Row>
      <Row label={t('Largest cache size')}>
        <NumberField
          aria-label={t('Largest cache size')}
          value={p.cfg.cacheLimitMb / 1024}
          min={0.5}
          max={500}
          step={0.5}
          decimals={1}
          unit="GB"
          onInput={(v) => upd('performance', { cacheLimitMb: Math.round(v * 1024) })}
        />
      </Row>
      <Row label={t('Cache in use')} hint={t('Proxies, waveforms and thumbnails. Made again when needed.')}>
        <div class="setting-line">
          <span class="muted mono">{t('{cacheBytes} MB', { cacheBytes: ((cacheBytes() ?? 0) / 1e6).toFixed(1) })}</span>
          <button class="btn" disabled={clearing()} onClick={() => void clearCache()}>
            {clearing() ? t('Clearing…') : t('Clear cache')}
          </button>
        </div>
      </Row>
      <Row
        label={t('Compatibility rendering')}
        hint={t('Turn on if the window stays empty or flickers. Used after a restart.')}
      >
        <Toggle
          aria-label={t('Compatibility rendering')}
          value={p.cfg.compatibilityRendering}
          onChange={(v) => upd('performance', { compatibilityRendering: v })}
        />
      </Row>
    </>
  );

  const device = (now: string | null | undefined, list: string[] | undefined): { value: string; label: string }[] => [
    { value: '', label: t('System default') },
    // A device that is unplugged right now keeps its place.
    ...[...new Set([...(list ?? []), ...(now ? [now] : [])])].map((d) => ({
      value: d,
      label: list && !list.includes(d) ? t('{d} (not connected)', { d }) : d,
    })),
  ];
  const Audio = (p: { cfg: AppSettings['audio'] }): JSX.Element => (
    <>
      <Row label={t('Output device')}>
        <Select
          aria-label={t('Output device')}
          value={p.cfg.outputDevice ?? ''}
          options={device(p.cfg.outputDevice, outDevices())}
          onChange={(v) => upd('audio', { outputDevice: v || null })}
        />
      </Row>
      <Row label={t('Input device')}>
        <Select
          aria-label={t('Input device')}
          value={p.cfg.inputDevice ?? ''}
          options={device(p.cfg.inputDevice, inDevices())}
          onChange={(v) => upd('audio', { inputDevice: v || null })}
        />
      </Row>
      <Row label={t('Sound while dragging the playhead')}>
        <Toggle
          aria-label={t('Sound while dragging the playhead')}
          value={p.cfg.scrubAudio}
          onChange={(v) => upd('audio', { scrubAudio: v })}
        />
      </Row>
    </>
  );

  const Editing = (p: { cfg: AppSettings['editing'] }): JSX.Element => (
    <>
      <Row label={t('Length of new pictures')}>
        <NumberField
          aria-label={t('Length of new pictures')}
          value={p.cfg.imageDurationMs / 1000}
          min={0.1}
          max={600}
          step={0.5}
          decimals={1}
          unit="s"
          onInput={(v) => upd('editing', { imageDurationMs: Math.round(v * 1000) })}
        />
      </Row>
      <Row label={t('Length of new transitions')}>
        <NumberField
          aria-label={t('Length of new transitions')}
          value={p.cfg.transitionDurationMs / 1000}
          min={0.1}
          max={10}
          step={0.1}
          decimals={1}
          unit="s"
          onInput={(v) => upd('editing', { transitionDurationMs: Math.round(v * 1000) })}
        />
      </Row>
      <Row label={t('Snapping distance')}>
        <NumberField
          aria-label={t('Snapping distance')}
          value={p.cfg.snapThresholdPx}
          min={1}
          max={40}
          decimals={0}
          unit="px"
          onInput={(v) => upd('editing', { snapThresholdPx: v })}
        />
      </Row>
    </>
  );

  const page = (id: Page, cfg: () => AppSettings): JSX.Element => {
    switch (id) {
      case 'general':
        return <General cfg={cfg().general} />;
      case 'performance':
        return <Performance cfg={cfg().performance} />;
      case 'audio':
        return <Audio cfg={cfg().audio} />;
      case 'editing':
        return <Editing cfg={cfg().editing} />;
    }
  };
  const resetPage = (): void => {
    upd(tab(), DEFAULTS[tab()]);
    if (tab() === 'general') {
      setThemePref('system');
      setUiScale(100);
    }
  };

  return (
    <Dialog
      title={t('Settings')}
      width={620}
      onClose={props.onClose}
      footer={
        <>
          <button
            class="icon-btn"
            aria-label={t('More settings actions')}
            title={t('More')}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({ x: r.left, y: r.top - 90 });
            }}
          >
            <Icon name="Ellipsis" size={15} />
          </button>
          <Show when={!query()}>
            <button class="btn" onClick={resetPage}>
              {t('Reset this page')}
            </button>
          </Show>
          <span style={{ flex: 1 }} />
          <button class="btn" onClick={props.onClose}>
            {t('Cancel')}
          </button>
          <button class="btn primary" onClick={() => void save()}>
            {t('Save')}
          </button>
        </>
      }
    >
      <label class="home-search setting-search">
        <Icon name="Search" size={14} />
        <input
          type="search"
          placeholder={t('Search settings')}
          aria-label={t('Search settings')}
          onInput={(e) => setQuery(e.currentTarget.value.trim().toLowerCase())}
          onKeyDown={(e) => e.key !== 'Escape' && e.stopPropagation()}
        />
      </label>
      <Show when={!query()}>
        <Tabs tabs={PAGES} value={tab()} onChange={(v) => setTab(v as Page)} />
      </Show>
      <Show when={s()}>
        {(cfg) => (
          <Query.Provider value={query}>
            <div class="form settings-form">
              <Show when={query()} fallback={<For each={[tab()]}>{(id) => page(id, cfg)}</For>}>
                <For each={PAGES}>{(p) => page(p.id, cfg)}</For>
              </Show>
            </div>
          </Query.Provider>
        )}
      </Show>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            onClose={() => setMenu(null)}
            items={[
              { label: t('Save settings to a file…'), action: () => void saveFile() },
              { label: t('Load settings from a file…'), action: () => void loadFile() },
            ]}
          />
        )}
      </Show>
    </Dialog>
  );
}
