import { For, Show, type JSX } from 'solid-js';
import { Dialog } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import type { UpdateDownload, UpdateProgress } from '../../core/ipc/backend';
import { t } from '../../core/i18n';
import {
  canInstallInApp,
  installUpdate,
  isInstallingUpdate,
  latestUpdateInfo,
  openUpdateDownload,
  skipUpdateVersion,
  updateInstallError,
  updateInstallProgress,
  updateWaitsForExport,
} from '../../core/updater';

function formatBytes(bytes: number): string {
  if (bytes <= 0) return '';
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatDate(iso: string | null): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return null;
  return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
}

function downloadLabel(file: UpdateDownload): string {
  const name = file.name.toLowerCase();
  if (name.endsWith('.appimage')) return t('Linux AppImage (Universal)');
  if (name.endsWith('.deb')) return t('Debian / Ubuntu (.deb)');
  if (name.endsWith('.rpm')) return t('Fedora / RHEL (.rpm)');
  if (name.endsWith('.tar.gz')) return t('Portable Archive (.tar.gz)');
  if (name.endsWith('.exe')) return t('Windows Installer (.exe)');
  if (name.endsWith('.zip')) return t('Windows Portable (.zip)');
  return file.name;
}

function progressPercent(p: UpdateProgress | null): number | null {
  if (!p) return 0;
  if (p.phase !== 'downloading') return 100;
  if (!p.total) return null;
  return Math.min(100, (p.downloaded / p.total) * 100);
}

function progressLabel(p: UpdateProgress | null): string {
  if (!p) return t('Preparing update…');
  switch (p.phase) {
    case 'downloading':
      return p.total
        ? t('Downloading… {downloaded} of {total}', {
            downloaded: formatBytes(p.downloaded),
            total: formatBytes(p.total),
          })
        : t('Downloading… {downloaded}', { downloaded: formatBytes(p.downloaded) });
    case 'installing':
      return t('Installing…');
    case 'restarting':
      return t('Restarting Flickline…');
  }
}

/** Extracts concise human-readable highlight lines from GitHub Markdown release notes. */
function summarizeNotes(raw: string | null): string[] {
  if (!raw) return [];
  const lines = raw.split(/\r?\n/);
  const out: string[] = [];
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    // Stop before the download table boilerplate included in release notes.
    if (/^#{1,4}\s+direct\b/i.test(trimmed)) break;
    const cleaned = trimmed
      .replace(/^#{1,6}\s+/, '')
      .replace(/^[-*]\s+/, '• ')
      .replace(/\*\*(.*?)\*\*/g, '$1')
      .replace(/`([^`]+)`/g, '$1')
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1');
    if (cleaned) out.push(cleaned);
    if (out.length >= 16) break;
  }
  return out;
}

export function UpdateDialog(props: { onClose: () => void }): JSX.Element {
  const info = latestUpdateInfo;
  const notes = (): string[] => summarizeNotes(info()?.releaseNotes ?? null);
  const published = (): string | null => formatDate(info()?.publishedAt ?? null);
  const busy = isInstallingUpdate;
  const byHand = (): boolean => !canInstallInApp() || !!updateInstallError();

  const onDownload = (url: string | undefined): void => {
    if (url) void openUpdateDownload(url);
  };

  const onSkip = (): void => {
    const cur = info();
    if (cur) skipUpdateVersion(cur.latestVersion);
    props.onClose();
  };

  // An installation runs to its end; the dialog stays until the app closes.
  const onClose = (): void => {
    if (!busy()) props.onClose();
  };

  return (
    <Dialog
      title={t('Update available')}
      width={520}
      onClose={onClose}
      footer={
        <>
          <button class="btn ghost" style={{ 'margin-inline-end': 'auto' }} disabled={busy()} onClick={onSkip}>
            {t('Skip this version')}
          </button>
          <button class="btn" disabled={busy()} onClick={onClose}>
            {t('Remind me later')}
          </button>
          <Show when={info()}>
            <Show
              when={!byHand()}
              fallback={
                <button class="btn primary" onClick={() => onDownload(info()?.downloads[0]?.url ?? info()?.releaseUrl)}>
                  <Icon name="Download" size={14} />
                  {updateInstallError() ? t('Download manually') : t('Download update')}
                </button>
              }
            >
              <button
                class="btn primary"
                disabled={busy() || updateWaitsForExport()}
                onClick={() => void installUpdate()}
              >
                <Icon name="RefreshCw" size={14} />
                {busy() ? t('Updating…') : t('Update now')}
              </button>
            </Show>
          </Show>
        </>
      }
    >
      <Show when={info()}>
        {(u) => (
          <div class="update-dialog">
            <div class="update-banner">
              <span class="update-icon" aria-hidden="true">
                <Icon name="ArrowUpCircle" size={22} />
              </span>
              <div class="update-meta">
                <div class="update-heading">{`Flickline v${u().latestVersion}`}</div>
                <div class="update-versions muted">
                  <span class="mono">v{u().currentVersion}</span>
                  <span aria-hidden="true">→</span>
                  <span class="mono update-new">v{u().latestVersion}</span>
                  <Show when={published()}>{(d) => <span>{t('· Released {d}', { d: d() })}</span>}</Show>
                </div>
              </div>
            </div>

            <Show
              when={canInstallInApp()}
              fallback={
                <p class="update-copy">
                  {t(
                    'A newer version of Flickline is available on GitHub. Download the latest release to get bug fixes and new features.',
                  )}
                </p>
              }
            >
              <p class="update-copy">
                {t('Your project is saved, then Flickline closes and opens again with the new version.')}
              </p>
            </Show>

            <Show when={canInstallInApp() && !busy() && updateWaitsForExport()}>
              <p class="update-copy">{t('Finish or cancel the export first, then update')}</p>
            </Show>

            <Show when={busy()}>
              <div class="update-section" role="status" aria-live="polite">
                <div class="update-progress">
                  <div
                    classList={{ indeterminate: progressPercent(updateInstallProgress()) === null }}
                    style={{ width: `${progressPercent(updateInstallProgress()) ?? 100}%` }}
                  />
                </div>
                <div class="muted update-progress-label">{progressLabel(updateInstallProgress())}</div>
              </div>
            </Show>

            <Show when={updateInstallError()}>
              {(err) => (
                <div class="update-error" role="alert">
                  <Icon name="TriangleAlert" size={14} />
                  <div>
                    <div>{t('The update could not be installed automatically.')}</div>
                    <div class="muted">{err()}</div>
                    <button class="btn ghost sm" onClick={() => void installUpdate()}>
                      {t('Try again')}
                    </button>
                  </div>
                </div>
              )}
            </Show>

            <Show when={notes().length > 0}>
              <div class="update-section">
                <div class="update-section-title">{t('What’s new')}</div>
                <div class="update-notes">
                  <For each={notes()}>{(line) => <div class="update-note-line">{line}</div>}</For>
                </div>
              </div>
            </Show>

            <Show when={byHand() && u().downloads.length > 0}>
              <div class="update-section">
                <div class="update-section-title">{t('Direct downloads')}</div>
                <div class="update-assets">
                  <For each={u().downloads}>
                    {(file) => (
                      <button class="update-asset-row" onClick={() => onDownload(file.url)}>
                        <Icon name="Download" size={14} />
                        <span class="update-asset-name">{downloadLabel(file)}</span>
                        <Show when={file.size > 0}>
                          <span class="mono muted update-asset-size">{formatBytes(file.size)}</span>
                        </Show>
                      </button>
                    )}
                  </For>
                </div>
              </div>
            </Show>

            <div class="update-release-link">
              <button class="btn ghost sm" onClick={() => onDownload(u().releaseUrl)}>
                <Icon name="ExternalLink" size={13} />
                {t('View release page on GitHub')}
              </button>
            </div>
          </div>
        )}
      </Show>
    </Dialog>
  );
}
