// Updates: looks for a release, and installs it in the app where that is possible (ADR-0022).
import { createSignal } from 'solid-js';
import { api } from './ipc';
import type { UpdateInfo, UpdateProgress } from './ipc/backend';
import { setUi, toast } from './store/ui';
import { openJobs } from './store/exports';
import { t, tMessage } from './i18n';
import { UI_VERSION } from './version';

const LS_SKIPPED = 'flickline.update.skippedVersion';
/** The version being installed; read by the next start to tell how it went. */
const LS_PENDING = 'flickline.update.pendingVersion';
const STARTUP_DELAY_MS = 1500;

const [checking, setChecking] = createSignal(false);
const [updateInfo, setUpdateInfo] = createSignal<UpdateInfo | null>(null);
const [currentVersion, setCurrentVersion] = createSignal(UI_VERSION);
const [skippedVersion, setSkippedVersion] = createSignal<string | null>(stored(LS_SKIPPED));
const [installing, setInstalling] = createSignal(false);
const [progress, setProgress] = createSignal<UpdateProgress | null>(null);
const [installError, setInstallError] = createSignal<string | null>(null);

export {
  checking as isCheckingForUpdates,
  currentVersion as appVersion,
  installError as updateInstallError,
  installing as isInstallingUpdate,
  progress as updateInstallProgress,
  updateInfo as latestUpdateInfo,
};

function stored(key: string): string | null {
  try {
    return localStorage.getItem(key) || null;
  } catch {
    return null;
  }
}

function store(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    /* storage unavailable */
  }
}

export function skipUpdateVersion(version: string | null): void {
  setSkippedVersion(version);
  store(LS_SKIPPED, version);
}

/** True when there is a newer release that was not skipped. */
export function hasAvailableUpdate(): boolean {
  const info = updateInfo();
  return !!info?.updateAvailable && skippedVersion() !== info.latestVersion;
}

/** True when this copy can install the release found by itself. */
export function canInstallInApp(): boolean {
  const kind = updateInfo()?.installKind;
  return !!kind && kind !== 'manual';
}

/** An update closes the app, so it waits for exports. */
export const updateWaitsForExport = (): boolean => openJobs().length > 0;

/**
 * Looks for a newer release. A `silent` check (at startup) says nothing when there is no
 * update, no network, or the version was skipped.
 */
export async function checkForUpdates(options: { silent?: boolean } = {}): Promise<UpdateInfo | null> {
  const silent = options.silent ?? false;
  if (installing()) {
    setUi('dialog', 'update');
    return updateInfo();
  }
  if (checking()) return updateInfo();
  setChecking(true);
  try {
    const info = await api().checkForUpdates();
    setCurrentVersion(info.currentVersion);
    setUpdateInfo(info);
    if (info.updateAvailable) {
      if (!silent && skippedVersion() === info.latestVersion) skipUpdateVersion(null);
      if (hasAvailableUpdate()) {
        setInstallError(null);
        setUi('dialog', 'update');
      }
    } else if (!silent) {
      toast(t('Flickline v{currentVersion} is up to date', { currentVersion: info.currentVersion }));
    }
    return info;
  } catch (e) {
    if (!silent) toast(t('Update check failed: {msg}', { msg: tMessage(e) }), 'error');
    return null;
  } finally {
    setChecking(false);
  }
}

/**
 * Downloads and installs the release. When that worked the app closes and the new version
 * opens, so `installing` stays set; otherwise the reason is in `updateInstallError`.
 */
export async function installUpdate(): Promise<void> {
  const info = updateInfo();
  if (installing() || !info || !canInstallInApp() || updateWaitsForExport()) return;
  setInstalling(true);
  setInstallError(null);
  setProgress(null);
  store(LS_PENDING, info.latestVersion);
  try {
    await api().installUpdate(setProgress);
  } catch (e) {
    store(LS_PENDING, null);
    setInstallError(tMessage(e));
    setInstalling(false);
    setProgress(null);
  }
}

export async function openUpdateDownload(url: string): Promise<void> {
  try {
    await api().openUrl(url);
  } catch (e) {
    toast(tMessage(e), 'error');
  }
}

/** After an update: says that it worked, or that the old version is still here. */
function reportFinishedUpdate(version: string): void {
  const pending = stored(LS_PENDING);
  if (!pending) return;
  store(LS_PENDING, null);
  if (pending === version) toast(t('Flickline was updated to v{version}', { version }));
  else toast(t('The update to v{version} was not installed', { version: pending }), 'error');
}

/** Reports a finished update and, if the settings allow it, looks for a new one. */
export function scheduleStartupUpdateCheck(delayMs = STARTUP_DELAY_MS): () => void {
  let cancelled = false;
  void api()
    .appVersion()
    .then((v) => {
      if (cancelled || !v) return;
      setCurrentVersion(v);
      reportFinishedUpdate(v);
    })
    .catch(() => undefined);

  const timer = window.setTimeout(() => {
    void api()
      .getSettings()
      .then((settings) => {
        if (!cancelled && settings.general.checkUpdates) void checkForUpdates({ silent: true });
      })
      .catch(() => undefined);
  }, delayMs);

  return () => {
    cancelled = true;
    window.clearTimeout(timer);
  };
}

export function resetUpdaterStateForTest(): void {
  setChecking(false);
  setUpdateInfo(null);
  setCurrentVersion(UI_VERSION);
  skipUpdateVersion(null);
  store(LS_PENDING, null);
  setInstalling(false);
  setProgress(null);
  setInstallError(null);
}
