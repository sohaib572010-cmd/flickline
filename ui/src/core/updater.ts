// Application version-check service and reactive state.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import type { UpdateInfo, UpdateInstallKind, UpdateProgress } from './ipc/backend';
import { setUi, toast } from './store/ui';
import { t, tMessage } from './i18n';
import { UI_VERSION } from './version';

const LS_SKIPPED = 'flickline.update.skippedVersion';
const STARTUP_DELAY_MS = 1500;

const [checking, setChecking] = createSignal(false);
const [updateInfo, setUpdateInfo] = createSignal<UpdateInfo | null>(null);
const [updateError, setUpdateError] = createSignal<string | null>(null);
const [currentVersion, setCurrentVersion] = createSignal(UI_VERSION);
const [skippedVersion, setSkippedVersion] = createSignal<string | null>(readSkipped());
const [installKind, setInstallKind] = createSignal<UpdateInstallKind>('manual');
const [installing, setInstalling] = createSignal(false);
const [installProgress, setInstallProgress] = createSignal<UpdateProgress | null>(null);
const [installError, setInstallError] = createSignal<string | null>(null);

function readSkipped(): string | null {
  try {
    return localStorage.getItem(LS_SKIPPED) || null;
  } catch {
    return null;
  }
}

export function skipUpdateVersion(version: string): void {
  setSkippedVersion(version);
  try {
    localStorage.setItem(LS_SKIPPED, version);
  } catch {
    /* storage unavailable */
  }
}

export function clearSkippedUpdateVersion(): void {
  setSkippedVersion(null);
  try {
    localStorage.removeItem(LS_SKIPPED);
  } catch {
    /* storage unavailable */
  }
}

/** True when a newer release was found and the user has not chosen to skip it. */
export function hasAvailableUpdate(): boolean {
  const info = updateInfo();
  return !!info && info.updateAvailable && skippedVersion() !== info.latestVersion;
}

export function isCheckingForUpdates(): boolean {
  return checking();
}

export function latestUpdateInfo(): UpdateInfo | null {
  return updateInfo();
}

export function lastUpdateError(): string | null {
  return updateError();
}

export function appVersion(): string {
  return currentVersion();
}

/**
 * Checks GitHub Releases for a newer version of Flickline.
 * When `silent` is true (automatic startup check):
 * - Network/API errors are suppressed so offline usage stays quiet.
 * - Previously skipped versions do not pop up the prompt dialog.
 */
export async function checkForUpdates(options: { silent?: boolean } = {}): Promise<UpdateInfo | null> {
  const silent = options.silent ?? false;
  if (checking()) return updateInfo();
  setChecking(true);
  setUpdateError(null);
  try {
    const info = await api().checkForUpdates();
    setCurrentVersion(info.currentVersion);
    setUpdateInfo(info);
    if (info.updateAvailable) {
      if (!silent || skippedVersion() !== info.latestVersion) {
        if (!silent && skippedVersion() === info.latestVersion) {
          clearSkippedUpdateVersion();
        }
        setUi('dialog', 'update');
      }
    } else if (!silent) {
      toast(t('Flickline v{currentVersion} is up to date', { currentVersion: info.currentVersion }));
    }
    return info;
  } catch (e) {
    const msg = tMessage(e);
    setUpdateError(msg);
    if (!silent) {
      toast(t('Update check failed: {msg}', { msg }), 'error');
    }
    return null;
  } finally {
    setChecking(false);
  }
}

/** How this copy was installed (decides between in-app install and manual download). */
export function updateInstallKind(): UpdateInstallKind {
  return installKind();
}

/** True when this installation can download and install updates by itself. */
export function canInstallInApp(): boolean {
  return installKind() !== 'manual';
}

export function isInstallingUpdate(): boolean {
  return installing();
}

export function updateInstallProgress(): UpdateProgress | null {
  return installProgress();
}

export function updateInstallError(): string | null {
  return installError();
}

/** Reads the install kind from the backend; failures leave the safe `manual` default. */
export async function refreshInstallKind(): Promise<UpdateInstallKind> {
  try {
    setInstallKind(await api().updateInstallKind());
  } catch {
    setInstallKind('manual');
  }
  return installKind();
}

/**
 * Downloads, verifies and installs the latest release in-app. The backend saves
 * the open project and restarts Flickline when done, so on success this promise
 * never settles; it only resolves after a failure (with the error recorded).
 */
export async function installUpdate(): Promise<void> {
  if (installing() || !canInstallInApp()) return;
  setInstalling(true);
  setInstallError(null);
  setInstallProgress(null);
  try {
    await api().installUpdate((p) => setInstallProgress(p));
  } catch (e) {
    setInstallError(tMessage(e));
    setInstallProgress(null);
  } finally {
    setInstalling(false);
  }
}

/** Opens a GitHub release or asset download URL in the user's browser. */
export async function openUpdateDownload(url: string): Promise<void> {
  try {
    await api().openUrl(url);
  } catch (e) {
    toast(tMessage(e), 'error');
  }
}

/**
 * Loads the current app version immediately and schedules a non-blocking
 * startup update check if enabled in user settings. Returns a cleanup hook.
 */
export function scheduleStartupUpdateCheck(delayMs = STARTUP_DELAY_MS): () => void {
  let cancelled = false;
  void api()
    .appVersion()
    .then((v) => {
      if (!cancelled && v) setCurrentVersion(v);
    })
    .catch(() => undefined);

  void refreshInstallKind();

  const timer = window.setTimeout(() => {
    if (cancelled) return;
    void api()
      .getSettings()
      .then((settings) => {
        if (cancelled) return;
        if (settings.general.checkUpdates) {
          void checkForUpdates({ silent: true });
        }
      })
      .catch(() => undefined);
  }, delayMs);

  return () => {
    cancelled = true;
    window.clearTimeout(timer);
  };
}

/** Resets module-level signals between unit tests. */
export function resetUpdaterStateForTest(): void {
  setChecking(false);
  setUpdateInfo(null);
  setUpdateError(null);
  setCurrentVersion(UI_VERSION);
  clearSkippedUpdateVersion();
  setInstallKind('manual');
  setInstalling(false);
  setInstallProgress(null);
  setInstallError(null);
}
