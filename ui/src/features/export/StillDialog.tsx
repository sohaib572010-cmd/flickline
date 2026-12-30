import { Show, createMemo, createSignal, onMount, type JSX } from 'solid-js';
import './export.css';
import { Dialog, Select } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { api } from '../../core/ipc';
import type { ImageFormat } from '../../core/ipc/model';
import { pref, setPref } from '../../core/library';
import { playhead } from '../../core/store/playback';
import { project } from '../../core/store/project';
import { toast } from '../../core/store/ui';
import { ltr, t, t as tr, tMessage } from '../../core/i18n';
import { baseName } from '../../core/util';

/** Puts the frame at `t` on the clipboard as a picture. */
export async function copyFrame(t: number): Promise<void> {
  const url = api().frameUrl(t, project.settings?.canvas.width ?? 1920);
  if (!url) return;
  try {
    // Handed over as a promise: the browser only accepts a write that starts with the click.
    const png = fetch(url)
      .then((r) => r.blob())
      .then((b) => new Blob([b], { type: 'image/png' }));
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
    toast(tr('Frame copied'));
  } catch (e) {
    toast(tr('The frame could not be copied: {e}', { e: tMessage(e) }), 'error');
  }
}

export function StillDialog(props: { onClose: () => void }): JSX.Element {
  const at = playhead();
  const canvas = project.settings?.canvas ?? { width: 1920, height: 1080 };
  const [format, setFormat] = createSignal(pref('still.format', 'png') as ImageFormat);
  const [scale, setScale] = createSignal(pref('still.scale', '1'));
  const [folder, setFolder] = createSignal(pref('still.folder', ''));
  const [busy, setBusy] = createSignal(false);
  const preview = createMemo(() => api().frameUrl(at, 720));
  const size = (k: string): [number, number] => [
    Math.round(canvas.width * Number(k)),
    Math.round(canvas.height * Number(k)),
  ];
  onMount(() => {
    if (!folder())
      void api()
        .appPaths()
        .then((p) => setFolder((f) => f || p.exports))
        .catch(() => undefined);
  });
  const save = async (): Promise<void> => {
    setBusy(true);
    try {
      const path = await api().exportStill(at, { folder: folder(), format: format(), width: size(scale())[0] });
      setPref('still.format', format());
      setPref('still.scale', scale());
      setPref('still.folder', folder());
      toast(t('Saved {path}', { path: baseName(path) }));
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t('Save frame as a picture')}
      width={520}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" onClick={() => void copyFrame(at)}>
            <Icon name="Copy" size={13} /> {t('Copy')}
          </button>
          <button class="btn primary" disabled={busy()} onClick={() => void save()}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div class="form">
        <div class="export-cover still">
          <Show when={preview()} fallback={<Icon name="Image" size={28} />}>
            {(src) => <img src={src()} alt="" />}
          </Show>
        </div>
        <div class="frow">
          <span>{t('Format')}</span>
          <Select<ImageFormat>
            aria-label={t('Format')}
            value={format()}
            onChange={setFormat}
            options={[
              { value: 'png', label: 'PNG' },
              { value: 'jpeg', label: 'JPEG' },
              { value: 'webp', label: 'WebP' },
            ]}
          />
        </div>
        <div class="frow">
          <span>{t('Size')}</span>
          <Select
            aria-label={t('Size')}
            value={scale()}
            onChange={setScale}
            options={['0.25', '0.5', '1', '2']
              .filter((k) => Math.max(...size(k)) <= 8192)
              .map((k) => ({ value: k, label: ltr(size(k).join(' × ')) }))}
          />
        </div>
        <div class="frow">
          <span>{t('Folder')}</span>
          <div class="export-pair">
            <input
              class="field"
              aria-label={t('Folder')}
              dir="ltr"
              value={folder()}
              onInput={(e) => setFolder(e.currentTarget.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
            <button
              class="icon-btn"
              aria-label={t('Choose folder')}
              title={t('Choose folder')}
              onClick={() =>
                void api()
                  .pickFolder()
                  .then((p) => p && setFolder(p))
              }
            >
              <Icon name="FolderOpen" size={15} />
            </button>
          </div>
        </div>
      </div>
    </Dialog>
  );
}
