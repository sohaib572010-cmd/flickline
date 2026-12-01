import { For, Show, createResource, createSignal, type JSX } from 'solid-js';
import { Dialog, Select, Tabs, Toggle } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { AppSettings, Rational } from '../../core/ipc/model';
import { project } from '../../core/store/project';
import { run } from '../../core/actions';
import { toast } from '../../core/store/ui';
import { setThemePref, themePref, type ThemePref } from '../../core/theme';
import { appVersion, checkForUpdates, isCheckingForUpdates } from '../../core/updater';

function Row(props: { label: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="frow" style={{ 'margin-bottom': '10px' }}>
      <span>{props.label}</span>
      <div>{props.children}</div>
    </div>
  );
}

export function SettingsDialog(props: { onClose: () => void }): JSX.Element {
  const [tab, setTab] = createSignal('general');
  const [s, { mutate }] = createResource(() => api().getSettings());
  const [outDevices] = createResource(() => api().listAudioDevices());
  const [inDevices] = createResource(() => api().listInputDevices());
  const [cacheBytes, { refetch: refetchCache }] = createResource(() => api().cacheSizeBytes());
  const [clearing, setClearing] = createSignal(false);
  const upd = (f: (x: AppSettings) => AppSettings): void => {
    const cur = s();
    if (cur) mutate(f(structuredClone(cur)));
  };
  const save = async (): Promise<void> => {
    const cur = s();
    if (cur) {
      await api().setSettings(cur);
      await api().setAudioDevice(cur.audio.outputDevice ?? null);
    }
    toast('Settings saved');
    props.onClose();
  };
  const clearCache = async (): Promise<void> => {
    setClearing(true);
    try {
      const freed = await api().clearCache();
      await refetchCache();
      toast(`Cleared ${(freed / 1e6).toFixed(1)} MB of cache`);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setClearing(false);
    }
  };
  return (
    <Dialog
      title="Settings"
      width={600}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" onClick={props.onClose}>
            Cancel
          </button>
          <button class="btn primary" onClick={() => void save()}>
            Save
          </button>
        </>
      }
    >
      <Tabs
        tabs={[
          { id: 'general', label: 'General' },
          { id: 'performance', label: 'Performance' },
          { id: 'audio', label: 'Audio' },
          { id: 'editing', label: 'Editing' },
        ]}
        value={tab()}
        onChange={setTab}
      />
      <div style={{ padding: '14px 4px' }}>
        <Show when={s()}>
          {(cfg) => (
            <>
              <Show when={tab() === 'general'}>
                <Row label="Draft location">
                  <input
                    class="field"
                    style={{ width: '100%' }}
                    value={cfg().general.projectsRoot ?? '~/Videos/Flickline/Projects'}
                    onInput={(e) => upd((x) => ((x.general.projectsRoot = e.currentTarget.value), x))}
                  />
                </Row>
                <Row label="Autosave delay (s)">
                  <input
                    class="field"
                    type="number"
                    min={1}
                    max={60}
                    value={cfg().general.autosaveSeconds}
                    onInput={(e) => upd((x) => ((x.general.autosaveSeconds = Number(e.currentTarget.value)), x))}
                  />
                </Row>
                <Row label="Language">
                  <Select
                    value={cfg().general.language}
                    options={[{ value: 'en', label: 'English' }]}
                    onChange={(v) => upd((x) => ((x.general.language = v), x))}
                  />
                </Row>
                <Row label="Theme">
                  <Select<ThemePref>
                    value={themePref()}
                    options={[
                      { value: 'system', label: 'Match system' },
                      { value: 'dark', label: 'Dark' },
                      { value: 'light', label: 'Light' },
                    ]}
                    onChange={setThemePref}
                  />
                </Row>
                <Row label="Check for updates on startup">
                  <Toggle
                    value={cfg().general.checkUpdates}
                    onChange={(v) => upd((x) => ((x.general.checkUpdates = v), x))}
                  />
                </Row>
                <Row label="Version">
                  <div style={{ display: 'flex', 'align-items': 'center', gap: '10px' }}>
                    <span class="muted mono">v{appVersion()}</span>
                    <button
                      class="btn"
                      disabled={isCheckingForUpdates()}
                      onClick={() => void checkForUpdates({ silent: false })}
                    >
                      {isCheckingForUpdates() ? 'Checking…' : 'Check for updates'}
                    </button>
                  </div>
                </Row>
              </Show>
              <Show when={tab() === 'performance'}>
                <Row label="GPU adapter">
                  <input
                    class="field"
                    value={cfg().performance.gpuAdapter}
                    onInput={(e) => upd((x) => ((x.performance.gpuAdapter = e.currentTarget.value), x))}
                  />
                </Row>
                <Row label="Hardware decoding">
                  <Toggle
                    value={cfg().performance.hwDecode}
                    onChange={(v) => upd((x) => ((x.performance.hwDecode = v), x))}
                  />
                </Row>
                <Row label="Hardware encoding">
                  <Toggle
                    value={cfg().performance.hwEncode}
                    onChange={(v) => upd((x) => ((x.performance.hwEncode = v), x))}
                  />
                </Row>
                <Row label="Preview quality">
                  <Select
                    value={cfg().performance.previewQuality}
                    options={[
                      { value: 'full', label: 'Full' },
                      { value: 'half', label: 'Half' },
                      { value: 'quarter', label: 'Quarter' },
                    ]}
                    onChange={(v) => upd((x) => ((x.performance.previewQuality = v), x))}
                  />
                </Row>
                <Row label="Auto proxy ≥ height">
                  <input
                    class="field"
                    type="number"
                    value={cfg().performance.proxyThresholdHeight}
                    onInput={(e) =>
                      upd((x) => ((x.performance.proxyThresholdHeight = Number(e.currentTarget.value)), x))
                    }
                  />
                </Row>
                <Row label="Cache limit (MB)">
                  <input
                    class="field"
                    type="number"
                    value={cfg().performance.cacheLimitMb}
                    onInput={(e) => upd((x) => ((x.performance.cacheLimitMb = Number(e.currentTarget.value)), x))}
                  />
                </Row>
                <Row label="Derived cache">
                  <div style={{ display: 'flex', 'align-items': 'center', gap: '10px' }}>
                    <span class="muted mono">{((cacheBytes() ?? 0) / 1e6).toFixed(1)} MB used</span>
                    <button class="btn" disabled={clearing()} onClick={() => void clearCache()}>
                      {clearing() ? 'Clearing…' : 'Clear cache'}
                    </button>
                  </div>
                </Row>
                <Row label="Compatibility rendering">
                  <Toggle
                    value={cfg().performance.compatibilityRendering}
                    onChange={(v) => upd((x) => ((x.performance.compatibilityRendering = v), x))}
                  />
                </Row>
              </Show>
              <Show when={tab() === 'audio'}>
                <Row label="Output device">
                  <Select
                    value={cfg().audio.outputDevice ?? ''}
                    options={[
                      { value: '', label: 'System default' },
                      ...(outDevices() ?? []).map((d) => ({ value: d, label: d })),
                    ]}
                    onChange={(v) => upd((x) => ((x.audio.outputDevice = v || null), x))}
                  />
                </Row>
                <Row label="Input device">
                  <Select
                    value={cfg().audio.inputDevice ?? ''}
                    options={[
                      { value: '', label: 'System default' },
                      ...(inDevices() ?? []).map((d) => ({ value: d, label: d })),
                    ]}
                    onChange={(v) => upd((x) => ((x.audio.inputDevice = v || null), x))}
                  />
                </Row>
                <Row label="Scrubbing audio">
                  <Toggle value={cfg().audio.scrubAudio} onChange={(v) => upd((x) => ((x.audio.scrubAudio = v), x))} />
                </Row>
              </Show>
              <Show when={tab() === 'editing'}>
                <Row label="Image duration (s)">
                  <input
                    class="field"
                    type="number"
                    step={0.5}
                    value={cfg().editing.imageDurationMs / 1000}
                    onInput={(e) =>
                      upd((x) => ((x.editing.imageDurationMs = Math.round(Number(e.currentTarget.value) * 1000)), x))
                    }
                  />
                </Row>
                <Row label="Transition duration (s)">
                  <input
                    class="field"
                    type="number"
                    step={0.1}
                    value={cfg().editing.transitionDurationMs / 1000}
                    onInput={(e) =>
                      upd(
                        (x) => ((x.editing.transitionDurationMs = Math.round(Number(e.currentTarget.value) * 1000)), x),
                      )
                    }
                  />
                </Row>
                <Row label="Snap threshold (px)">
                  <input
                    class="field"
                    type="number"
                    value={cfg().editing.snapThresholdPx}
                    onInput={(e) => upd((x) => ((x.editing.snapThresholdPx = Number(e.currentTarget.value)), x))}
                  />
                </Row>
              </Show>
            </>
          )}
        </Show>
      </div>
    </Dialog>
  );
}

const FPS_OPTIONS: { value: string; label: string }[] = [
  '24000/1001',
  '24/1',
  '25/1',
  '30000/1001',
  '30/1',
  '50/1',
  '60000/1001',
  '60/1',
].map((v) => ({
  value: v,
  label: (Number(v.split('/')[0]) / Number(v.split('/')[1])).toFixed(3).replace(/\.?0+$/, ''),
}));

export function ProjectSettingsDialog(props: { onClose: () => void }): JSX.Element {
  const s = project.settings;
  const [w, setW] = createSignal(s?.canvas.width ?? 1920);
  const [h, setH] = createSignal(s?.canvas.height ?? 1080);
  const [rate, setRate] = createSignal(s ? `${s.fps.num}/${s.fps.den}` : '30/1');
  const [proxy, setProxy] = createSignal(s?.proxyMode ?? false);
  const [arrange, setArrange] = createSignal(s?.arrangeLayers ?? true);
  const [copy, setCopy] = createSignal(s?.copyMedia ?? false);
  const save = async (): Promise<void> => {
    if (!s) return;
    const [n, d] = rate().split('/').map(Number);
    const fps: Rational = { num: n ?? 30, den: d ?? 1 };
    const ok = await run({
      type: 'setProjectSettings',
      settings: {
        ...s,
        canvas: { width: w(), height: h(), preset: 'custom' },
        fps,
        proxyMode: proxy(),
        arrangeLayers: arrange(),
        copyMedia: copy(),
      },
    });
    if (ok) props.onClose();
  };
  return (
    <Dialog
      title="Project settings"
      width={480}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" onClick={props.onClose}>
            Cancel
          </button>
          <button class="btn primary" onClick={() => void save()}>
            Save
          </button>
        </>
      }
    >
      <Row label="Resolution">
        <div style={{ display: 'flex', gap: '6px', 'align-items': 'center' }}>
          <input
            class="field"
            type="number"
            value={w()}
            style={{ width: '90px' }}
            onInput={(e) => setW(Number(e.currentTarget.value))}
          />{' '}
          ×
          <input
            class="field"
            type="number"
            value={h()}
            style={{ width: '90px' }}
            onInput={(e) => setH(Number(e.currentTarget.value))}
          />
        </div>
      </Row>
      <Row label="Frame rate">
        <Select value={rate()} options={FPS_OPTIONS} onChange={setRate} />
      </Row>
      <Row label="Imported media">
        <Select
          value={copy() ? 'copy' : 'stay'}
          options={[
            { value: 'stay', label: 'Stay in original location' },
            { value: 'copy', label: 'Copy to project' },
          ]}
          onChange={(v) => setCopy(v === 'copy')}
        />
      </Row>
      <Row label="Proxy">
        <Toggle value={proxy()} onChange={setProxy} />
      </Row>
      <Row label="Arrange layers">
        <Toggle value={arrange()} onChange={setArrange} />
      </Row>
    </Dialog>
  );
}

export function AboutDialog(props: { onClose: () => void }): JSX.Element {
  const libs = [
    'Tauri (MIT/Apache-2.0)',
    'wgpu (MIT/Apache-2.0)',
    'FFmpeg (LGPL/GPL, system library)',
    'cosmic-text / swash (MIT/Apache-2.0)',
    'SolidJS (MIT)',
    'Lucide icons (ISC)',
    'specta (MIT)',
    'rtrb, ebur128, realfft (MIT/Apache-2.0)',
    'Noto Emoji (system font, OFL/Apache-2.0) for built-in stickers',
    'Built-in effects, transitions, LUTs and SFX: original Flickline work (GPL-3.0-or-later / CC0)',
  ];
  return (
    <Dialog
      title="About Flickline"
      width={480}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" disabled={isCheckingForUpdates()} onClick={() => void checkForUpdates({ silent: false })}>
            {isCheckingForUpdates() ? 'Checking…' : 'Check for updates'}
          </button>
          <button class="btn primary" onClick={props.onClose}>
            Close
          </button>
        </>
      }
    >
      <p>
        Flickline {appVersion()} — a fast, offline video editor for Linux and Windows (GNU GPL v3.0 or later). No
        accounts, no cloud, no AI.
      </p>
      <h4>Third-party components</h4>
      <ul>
        <For each={libs}>{(l) => <li class="muted">{l}</li>}</For>
      </ul>
    </Dialog>
  );
}
