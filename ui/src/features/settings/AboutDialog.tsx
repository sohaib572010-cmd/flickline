import { For, type JSX } from 'solid-js';
import { Dialog } from '../../components/Controls';
import { t } from '../../core/i18n';
import { appVersion, checkForUpdates, isCheckingForUpdates } from '../../core/updater';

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
    t('Noto Emoji (system font, OFL/Apache-2.0) for built-in stickers'),
    t('Built-in effects, transitions, LUTs and SFX: original Flickline work (GPL-3.0-or-later / CC0)'),
  ];
  return (
    <Dialog
      title={t('About Flickline')}
      width={480}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" disabled={isCheckingForUpdates()} onClick={() => void checkForUpdates({ silent: false })}>
            {isCheckingForUpdates() ? t('Checking…') : t('Check for updates')}
          </button>
          <button class="btn primary" onClick={props.onClose}>
            {t('Close')}
          </button>
        </>
      }
    >
      <p>
        {t(
          'Flickline {appVersion} — a fast, offline video editor for Linux and Windows (GNU GPL v3.0 or later). No accounts, no cloud, no AI.',
          { appVersion: appVersion() },
        )}
      </p>
      <h4>{t('Third-party components')}</h4>
      <ul>
        <For each={libs}>
          {(l) => (
            <li class="muted" dir="auto">
              {l}
            </li>
          )}
        </For>
      </ul>
    </Dialog>
  );
}
