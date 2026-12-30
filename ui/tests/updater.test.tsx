import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { setBackend } from '../src/core/ipc';
import type { Backend, ExportJob, UpdateInfo, UpdateProgress } from '../src/core/ipc/backend';
import type { AppSettings } from '../src/core/ipc/model';
import { installExports } from '../src/core/store/exports';
import { setUi, ui } from '../src/core/store/ui';
import {
  appVersion,
  canInstallInApp,
  checkForUpdates,
  installUpdate,
  isInstallingUpdate,
  hasAvailableUpdate,
  resetUpdaterStateForTest,
  scheduleStartupUpdateCheck,
  skipUpdateVersion,
  updateInstallError,
} from '../src/core/updater';
import { UpdateDialog } from '../src/features/updates/UpdateDialog';

const SAMPLE_UPDATE: UpdateInfo = {
  currentVersion: '0.1.1',
  latestVersion: '0.2.0',
  updateAvailable: true,
  installKind: 'manual',
  releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.2.0',
  releaseNotes: '### Highlights in v0.2.0\n- **Faster timeline:** Snappier scrubbing\n- Bug fixes',
  publishedAt: '2026-12-10T10:00:00Z',
  downloads: [
    {
      name: 'Flickline-linux-x86_64.AppImage',
      url: 'https://github.com/sohaib572010-cmd/flickline/releases/download/v0.2.0/Flickline-linux-x86_64.AppImage',
      size: 48 * 1024 * 1024,
    },
    {
      name: 'Flickline-linux-amd64.deb',
      url: 'https://github.com/sohaib572010-cmd/flickline/releases/download/v0.2.0/Flickline-linux-amd64.deb',
      size: 42 * 1024 * 1024,
    },
  ],
};

const UP_TO_DATE: UpdateInfo = {
  currentVersion: '0.1.1',
  latestVersion: '0.1.1',
  updateAvailable: false,
  installKind: 'manual',
  releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.1.1',
  releaseNotes: null,
  publishedAt: null,
  downloads: [],
};

function makeSettings(checkUpdates: boolean): AppSettings {
  return {
    general: { projectsRoot: null, autosaveSeconds: 2, language: 'en', checkUpdates },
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
}

function stubBackend(overrides: Partial<Backend>): {
  checkForUpdates: ReturnType<typeof vi.fn>;
  openUrl: ReturnType<typeof vi.fn>;
} {
  const check = vi.fn<() => Promise<UpdateInfo>>().mockResolvedValue(UP_TO_DATE);
  const openUrl = vi.fn<(url: string) => Promise<void>>().mockResolvedValue(undefined);
  const fake = {
    kind: 'tauri' as const,
    appVersion: vi.fn<() => Promise<string>>().mockResolvedValue('0.1.1'),
    getSettings: vi.fn<() => Promise<AppSettings>>().mockResolvedValue(makeSettings(true)),
    checkForUpdates: check,
    openUrl,
    installUpdate: vi.fn().mockRejectedValue(new Error('not supported')),
    ...overrides,
  } as unknown as Backend;
  setBackend(fake);
  return { checkForUpdates: check, openUrl };
}

describe('version checker', () => {
  beforeEach(() => {
    resetUpdaterStateForTest();
    setUi({ dialog: null, toast: null });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('opens the update dialog when a newer version is available', async () => {
    stubBackend({ checkForUpdates: vi.fn().mockResolvedValue(SAMPLE_UPDATE) });
    const info = await checkForUpdates({ silent: true });
    expect(info?.latestVersion).toBe('0.2.0');
    expect(ui.dialog).toBe('update');
    expect(hasAvailableUpdate()).toBe(true);
    expect(appVersion()).toBe('0.1.1');
  });

  it('stays quiet on silent checks when already up to date, and toasts on manual checks', async () => {
    stubBackend({ checkForUpdates: vi.fn().mockResolvedValue(UP_TO_DATE) });
    await checkForUpdates({ silent: true });
    expect(ui.dialog).toBeNull();
    expect(ui.toast).toBeNull();
    expect(hasAvailableUpdate()).toBe(false);

    await checkForUpdates({ silent: false });
    expect(ui.dialog).toBeNull();
    expect(ui.toast?.text).toContain('0.1.1');
    expect(ui.toast?.kind).toBe('info');
  });

  it('suppresses network errors on silent checks and shows an error toast on manual checks', async () => {
    stubBackend({ checkForUpdates: vi.fn().mockRejectedValue(new Error('offline')) });
    const silentRes = await checkForUpdates({ silent: true });
    expect(silentRes).toBeNull();
    expect(ui.toast).toBeNull();

    const manualRes = await checkForUpdates({ silent: false });
    expect(manualRes).toBeNull();
    expect(ui.toast?.kind).toBe('error');
    expect(ui.toast?.text).toContain('offline');
  });

  it('respects skipped versions on silent checks but still shows on manual checks', async () => {
    stubBackend({ checkForUpdates: vi.fn().mockResolvedValue(SAMPLE_UPDATE) });
    skipUpdateVersion('0.2.0');

    await checkForUpdates({ silent: true });
    expect(ui.dialog).toBeNull();
    expect(hasAvailableUpdate()).toBe(false);

    await checkForUpdates({ silent: false });
    expect(ui.dialog).toBe('update');
    expect(hasAvailableUpdate()).toBe(true);
  });

  it('respects the checkUpdates setting on startup', async () => {
    vi.useFakeTimers();
    const check = vi.fn().mockResolvedValue(SAMPLE_UPDATE);
    stubBackend({
      getSettings: vi.fn().mockResolvedValue(makeSettings(false)),
      checkForUpdates: check,
    });

    const cancel = scheduleStartupUpdateCheck(50);
    await vi.advanceTimersByTimeAsync(100);
    expect(check).not.toHaveBeenCalled();
    cancel();
  });

  it('runs the startup check when enabled in settings', async () => {
    vi.useFakeTimers();
    const check = vi.fn().mockResolvedValue(SAMPLE_UPDATE);
    stubBackend({
      getSettings: vi.fn().mockResolvedValue(makeSettings(true)),
      checkForUpdates: check,
    });

    const cancel = scheduleStartupUpdateCheck(50);
    await vi.advanceTimersByTimeAsync(100);
    expect(check).toHaveBeenCalledTimes(1);
    expect(ui.dialog).toBe('update');
    cancel();
  });

  it('renders UpdateDialog and opens download URLs or skips versions', async () => {
    const openUrl = vi.fn<(url: string) => Promise<void>>().mockResolvedValue(undefined);
    stubBackend({ checkForUpdates: vi.fn().mockResolvedValue(SAMPLE_UPDATE), openUrl });
    await checkForUpdates({ silent: true });

    const onClose = vi.fn();
    const view = render(() => <UpdateDialog onClose={onClose} />);

    expect(screen.getByText('Flickline v0.2.0')).toBeTruthy();
    expect(screen.getByText('v0.1.1')).toBeTruthy();
    expect(screen.getByText('v0.2.0')).toBeTruthy();
    expect(screen.getByText('Linux AppImage (Universal)')).toBeTruthy();
    expect(screen.getByText('Debian / Ubuntu (.deb)')).toBeTruthy();

    fireEvent.click(screen.getByText('Download update'));
    expect(openUrl).toHaveBeenCalledWith(SAMPLE_UPDATE.downloads[0]?.url);

    fireEvent.click(screen.getByText('View release page on GitHub'));
    expect(openUrl).toHaveBeenCalledWith(SAMPLE_UPDATE.releaseUrl);

    fireEvent.click(screen.getByText('Skip this version'));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(hasAvailableUpdate()).toBe(false);

    view.unmount();
  });

  it('installs in-app with progress when the installation supports it', async () => {
    let report: ((p: UpdateProgress) => void) | undefined;
    let fail: ((e: Error) => void) | undefined;
    const install = vi.fn((onProgress: (p: UpdateProgress) => void) => {
      report = onProgress;
      return new Promise<void>((_, reject) => (fail = reject));
    });
    const openUrl = vi.fn<(url: string) => Promise<void>>().mockResolvedValue(undefined);
    stubBackend({
      checkForUpdates: vi.fn().mockResolvedValue({ ...SAMPLE_UPDATE, installKind: 'rpm' }),
      installUpdate: install,
      openUrl,
    });
    await checkForUpdates({ silent: true });
    const onClose = vi.fn();
    const view = render(() => <UpdateDialog onClose={onClose} />);

    const updateNow = await screen.findByText('Update now');
    expect(screen.queryByText('Download update')).toBeNull();
    fireEvent.click(updateNow);
    expect(install).toHaveBeenCalledTimes(1);
    expect(isInstallingUpdate()).toBe(true);
    expect(screen.getByText('Preparing update…')).toBeTruthy();

    report?.({ phase: 'downloading', downloaded: 1024 * 1024, total: 4 * 1024 * 1024 });
    expect(await screen.findByText('Downloading… 1.0 MB of 4.0 MB')).toBeTruthy();
    report?.({ phase: 'installing' });
    expect(await screen.findByText('Installing…')).toBeTruthy();

    // The dialog cannot be dismissed while the update is being installed.
    fireEvent.click(screen.getByText('Remind me later'));
    expect(onClose).not.toHaveBeenCalled();

    // A failure surfaces the error and falls back to the manual download.
    fail?.(new Error('signature mismatch'));
    expect(await screen.findByText('signature mismatch')).toBeTruthy();
    expect(isInstallingUpdate()).toBe(false);
    expect(updateInstallError()).toBe('signature mismatch');
    fireEvent.click(screen.getByText('Download manually'));
    expect(openUrl).toHaveBeenCalledWith(SAMPLE_UPDATE.downloads[0]?.url);

    view.unmount();
  });

  it('does not install by itself when this copy cannot', async () => {
    const install = vi.fn().mockResolvedValue(undefined);
    stubBackend({ checkForUpdates: vi.fn().mockResolvedValue(SAMPLE_UPDATE), installUpdate: install });
    await checkForUpdates({ silent: true });
    expect(canInstallInApp()).toBe(false);
    await installUpdate();
    expect(install).not.toHaveBeenCalled();
  });

  it('waits for exports', async () => {
    const install = vi.fn().mockResolvedValue(undefined);
    let report: ((jobs: ExportJob[]) => void) | undefined;
    stubBackend({
      checkForUpdates: vi.fn().mockResolvedValue({ ...SAMPLE_UPDATE, installKind: 'rpm' }),
      installUpdate: install,
      onExportJobs: (cb: (jobs: ExportJob[]) => void) => {
        report = cb;
        return () => undefined;
      },
      exportJobs: vi.fn().mockResolvedValue([]),
    });
    const stop = installExports();
    report?.([{ id: 'j', state: 'running', path: '/a.mp4' } as unknown as ExportJob]);
    await checkForUpdates({ silent: true });
    await installUpdate();
    expect(install).not.toHaveBeenCalled();
    report?.([]);
    await installUpdate();
    expect(install).toHaveBeenCalledTimes(1);
    stop();
  });

  it.each([
    ['0.2.0', 'info', 'was updated to v0.2.0'],
    ['0.1.1', 'error', 'v0.2.0 was not installed'],
  ])('tells after the restart how the update went (now v%s)', async (running, kind, text) => {
    vi.useFakeTimers();
    stubBackend({
      checkForUpdates: vi.fn().mockResolvedValue({ ...SAMPLE_UPDATE, installKind: 'rpm' }),
      installUpdate: vi.fn().mockResolvedValue(undefined),
      appVersion: vi.fn().mockResolvedValue(running),
      getSettings: vi.fn().mockResolvedValue(makeSettings(false)),
    });
    await checkForUpdates({ silent: true });
    await installUpdate();
    expect(isInstallingUpdate()).toBe(true);

    scheduleStartupUpdateCheck(50)();
    const stop = scheduleStartupUpdateCheck(50);
    await vi.advanceTimersByTimeAsync(10);
    expect(ui.toast?.kind).toBe(kind);
    expect(ui.toast?.text).toContain(text);

    // Said once.
    setUi('toast', null);
    scheduleStartupUpdateCheck(50);
    await vi.advanceTimersByTimeAsync(10);
    expect(ui.toast).toBeNull();
    stop();
  });
});
