import { For, Show, type JSX } from 'solid-js';
import { Dialog } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import type { UpdateAsset } from '../../core/ipc/backend';
import { latestUpdateInfo, openUpdateDownload, skipUpdateVersion } from '../../core/updater';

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

function assetLabel(asset: UpdateAsset): string {
  const lower = asset.name.toLowerCase();
  if (lower.endsWith('.appimage')) return 'Linux AppImage (Universal)';
  if (lower.endsWith('.deb')) return 'Debian / Ubuntu (.deb)';
  if (lower.endsWith('.rpm')) return 'Fedora / RHEL (.rpm)';
  if (lower.endsWith('.tar.gz')) return 'Portable Archive (.tar.gz)';
  if (lower.endsWith('.exe')) return 'Windows Installer (.exe)';
  if (lower.endsWith('.msi')) return 'Windows Installer (.msi)';
  if (lower.endsWith('.zip')) return 'Windows Portable (.zip)';
  if (lower.endsWith('.dmg')) return 'macOS Disk Image (.dmg)';
  return asset.name;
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
  const info = (): ReturnType<typeof latestUpdateInfo> => latestUpdateInfo();
  const primaryAsset = (): UpdateAsset | undefined => info()?.assets[0];
  const primaryUrl = (): string => primaryAsset()?.downloadUrl ?? info()?.releaseUrl ?? '';
  const notes = (): string[] => summarizeNotes(info()?.releaseNotes ?? null);
  const published = (): string | null => formatDate(info()?.publishedAt ?? null);

  const onDownload = (url: string): void => {
    if (!url) return;
    void openUpdateDownload(url);
  };

  const onSkip = (): void => {
    const cur = info();
    if (cur) skipUpdateVersion(cur.latestVersion);
    props.onClose();
  };

  return (
    <Dialog
      title="Update available"
      width={520}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn ghost" style={{ 'margin-right': 'auto' }} onClick={onSkip}>
            Skip this version
          </button>
          <button class="btn" onClick={props.onClose}>
            Remind me later
          </button>
          <Show when={info()}>
            <button class="btn primary" onClick={() => onDownload(primaryUrl())}>
              <Icon name="Download" size={14} />
              Download update
            </button>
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
                <div class="update-heading">{u().releaseName ?? `Flickline ${u().tagName}`}</div>
                <div class="update-versions muted">
                  <span class="mono">v{u().currentVersion}</span>
                  <span aria-hidden="true">→</span>
                  <span class="mono update-new">v{u().latestVersion}</span>
                  <Show when={published()}>{(d) => <span>· Released {d()}</span>}</Show>
                </div>
              </div>
            </div>

            <p class="update-copy">
              A newer version of Flickline is available on GitHub. Download the latest release to get bug fixes and new
              features.
            </p>

            <Show when={notes().length > 0}>
              <div class="update-section">
                <div class="update-section-title">What’s new</div>
                <div class="update-notes">
                  <For each={notes()}>{(line) => <div class="update-note-line">{line}</div>}</For>
                </div>
              </div>
            </Show>

            <Show when={u().assets.length > 0}>
              <div class="update-section">
                <div class="update-section-title">Direct downloads</div>
                <div class="update-assets">
                  <For each={u().assets}>
                    {(asset) => (
                      <button class="update-asset-row" onClick={() => onDownload(asset.downloadUrl)}>
                        <Icon name="Download" size={14} />
                        <span class="update-asset-name">{assetLabel(asset)}</span>
                        <Show when={asset.size > 0}>
                          <span class="mono muted update-asset-size">{formatBytes(asset.size)}</span>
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
                View release page on GitHub
              </button>
            </div>
          </div>
        )}
      </Show>
    </Dialog>
  );
}
