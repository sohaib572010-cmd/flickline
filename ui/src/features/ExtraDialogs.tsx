import { For, Show, createEffect, createMemo, createSignal, on, untrack, type JSX } from 'solid-js';
import { Dialog } from '../components/Controls';
import { Icon } from '../components/Icon';
import { api } from '../core/ipc';
import type { MediaAsset } from '../core/ipc/model';
import { duration, fps, project } from '../core/store/project';
import { playhead } from '../core/store/playback';
import { toast } from '../core/store/ui';
import { t } from '../core/i18n';
import { formatTimecode } from '../core/time';

// ---------------------------------------------------------------- Relink missing media

export function RelinkDialog(props: { onClose: () => void }): JSX.Element {
  const [busy, setBusy] = createSignal(false);
  const missing = (): MediaAsset[] =>
    project.mediaOrder.map((id) => project.media[id]).filter((m): m is MediaAsset => !!m && m.status !== 'ok');

  const locateOne = async (m: MediaAsset): Promise<void> => {
    const ext = m.name.split('.').pop();
    const picked = await api().pickFile(t('Locate {name}', { name: m.name }), ext ? [ext] : ['*']);
    if (!picked) return;
    setBusy(true);
    try {
      await api().relinkMedia(m.id, picked);
      toast(t('Relinked {name}', { name: m.name }));
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const scanFolder = async (): Promise<void> => {
    const folder = await api().pickFolder(t('Select folder to search for missing media'));
    if (!folder) return;
    setBusy(true);
    try {
      const hits = await api().findRelinkCandidates(folder);
      if (!hits.length) {
        toast(t('No matching files found in that folder'));
        return;
      }
      let ok = 0;
      for (const h of hits) {
        try {
          await api().relinkMedia(h.id, h.path);
          ok++;
        } catch {
          /* skip unreadable candidate */
        }
      }
      toast(t('Relinked {ok} of {n} matched files', { ok, n: hits.length }));
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={t('Relink missing media')}
      width={560}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn primary" disabled={busy() || !missing().length} onClick={() => void scanFolder()}>
            <Icon name="FolderSearch" size={14} /> {t('Search folder…')}
          </button>
          <button class="btn" onClick={props.onClose}>
            {t('Close')}
          </button>
        </>
      }
    >
      <Show
        when={missing().length}
        fallback={
          <div class="muted" style={{ padding: '12px 0' }}>
            {t('All media files are online.')}
          </div>
        }
      >
        <div class="list" style={{ 'max-height': '320px', overflow: 'auto' }}>
          <For each={missing()}>
            {(m) => (
              <div class="lrow" style={{ gap: '10px', padding: '8px 4px', 'border-bottom': '1px solid var(--border)' }}>
                <Icon name="TriangleAlert" size={15} />
                <div style={{ flex: 1, 'min-width': 0 }}>
                  <div>{m.name}</div>
                  <div class="muted" style={{ 'font-size': '11px', overflow: 'hidden', 'text-overflow': 'ellipsis' }}>
                    {m.path}
                  </div>
                </div>
                <button class="btn" disabled={busy()} onClick={() => void locateOne(m)}>
                  {t('Locate…')}
                </button>
              </div>
            )}
          </For>
        </div>
      </Show>
    </Dialog>
  );
}

// ---------------------------------------------------------------- Cover picker

export function CoverDialog(props: { onClose: () => void }): JSX.Element {
  const [time, setTime] = createSignal(playhead());
  const [busy, setBusy] = createSignal(false);
  // One picture at a time: the next one is requested when the last has loaded,
  // so dragging the slider never queues renders.
  const [shown, setShown] = createSignal(untrack(time));
  let loading = false;
  const next = (): void => {
    loading = shown() !== time();
    if (loading) setShown(time());
  };
  createEffect(on(time, () => !loading && next(), { defer: true }));
  const preview = createMemo(() => api().frameUrl(shown(), 720));
  const maxT = (): number => Math.max(1, duration());

  const saveFrame = async (): Promise<void> => {
    setBusy(true);
    try {
      await api().setCover(time(), null);
      toast(t('Project cover updated'));
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const pickImage = async (): Promise<void> => {
    const path = await api().pickFile(t('Choose cover image'), ['png', 'jpg', 'jpeg', 'webp']);
    if (!path) return;
    setBusy(true);
    try {
      await api().setCover(null, path);
      toast(t('Project cover updated from image'));
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={t('Edit project cover')}
      width={540}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" disabled={busy()} onClick={() => void pickImage()}>
            <Icon name="Image" size={14} /> {t('Import image…')}
          </button>
          <button class="btn primary" disabled={busy()} onClick={() => void saveFrame()}>
            {t('Use this frame')}
          </button>
          <button class="btn" onClick={props.onClose}>
            {t('Cancel')}
          </button>
        </>
      }
    >
      <div style={{ display: 'flex', 'flex-direction': 'column', gap: '12px' }}>
        <div
          class="export-cover"
          style={{
            width: '100%',
            height: '240px',
            display: 'flex',
            'align-items': 'center',
            'justify-content': 'center',
          }}
        >
          <Show when={preview()} fallback={<Icon name="Image" size={32} />}>
            {(src) => (
              <img
                src={src()}
                onLoad={next}
                onError={next}
                alt={t('Cover preview')}
                style={{ 'max-width': '100%', 'max-height': '100%' }}
              />
            )}
          </Show>
        </div>
        <div style={{ display: 'flex', 'align-items': 'center', gap: '10px' }}>
          <input
            type="range"
            min={0}
            max={maxT()}
            value={time()}
            style={{ flex: 1 }}
            aria-label={t('Cover frame time')}
            onInput={(e) => setTime(Number(e.currentTarget.value))}
          />
          <span class="mono muted">{formatTimecode(time(), fps())}</span>
        </div>
      </div>
    </Dialog>
  );
}
