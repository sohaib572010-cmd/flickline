import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { setBackend } from '../src/core/ipc';
import type { Backend, UpdateInfo } from '../src/core/ipc/backend';
import type { AppSettings } from '../src/core/ipc/model';
import { setUi, ui } from '../src/core/store/ui';
import {
  appVersion,
  checkForUpdates,
  hasAvailableUpdate,
  resetUpdaterStateForTest,
  scheduleStartupUpdateCheck,
  skipUpdateVersion,
} from '../src/core/updater';
import { UpdateDialog } from '../src/features/updates/UpdateDialog';

const SAMPLE_UPDATE: UpdateInfo = {
  currentVersion: '0.1.1',
  latestVersion: '0.2.0',
  tagName: 'v0.2.0',
  updateAvailable: true,
  releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.2.0',
  releaseName: 'Flickline v0.2.0',
  releaseNotes: '### Highlights in v0.2.0\n- **Faster timeline:** Snappier scrubbing\n- Bug fixes',
  publishedAt: '2026-12-10T10:00:00Z',
  assets: [
    {
      name: 'Flickline-linux-x86_64.AppImage',
      downloadUrl:
        'https://github.com/sohaib572010-cmd/flickline/releases/download/v0.2.0/Flickline-linux-x86_64.AppImage',
      size: 48 * 1024 * 1024,
    },
    {
      name: 'Flickline-linux-amd64.deb',
      downloadUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/download/v0.2.0/Flickline-linux-amd64.deb',
      size: 42 * 1024 * 1024,
    },
  ],
};

const UP_TO_DATE: UpdateInfo = {
  currentVersion: '0.1.1',
  latestVersion: '0.1.1',
  tagName: 'v0.1.1',
  updateAvailable: false,
  releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.1.1',
  releaseName: 'Flickline v0.1.1',
  releaseNotes: null,
  publishedAt: null,
  assets: [],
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
    audio: { outputDevice: null, inputDevice: null, scrubAudio: true },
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
    expect(openUrl).toHaveBeenCalledWith(SAMPLE_UPDATE.assets[0]?.downloadUrl);

    fireEvent.click(screen.getByText('View release page on GitHub'));
    expect(openUrl).toHaveBeenCalledWith(SAMPLE_UPDATE.releaseUrl);

    fireEvent.click(screen.getByText('Skip this version'));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(hasAvailableUpdate()).toBe(false);

    view.unmount();
  });
});
