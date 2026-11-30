import { For, Show, createResource, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Checkbox, Dialog } from '../components/Controls';
import { Icon } from '../components/Icon';
import { api } from '../core/ipc';
import type { MeterLevels } from '../core/ipc/backend';
import type { MediaAsset } from '../core/ipc/model';
import { duration, fps, project } from '../core/store/project';
import { playhead } from '../core/store/playback';
import { select, toast } from '../core/store/ui';
import { formatTimecode } from '../core/time';

// ---------------------------------------------------------------- Relink missing media

export function RelinkDialog(props: { onClose: () => void }): JSX.Element {
  const [busy, setBusy] = createSignal(false);
  const missing = (): MediaAsset[] =>
    project.mediaOrder.map((id) => project.media[id]).filter((m): m is MediaAsset => !!m && m.status !== 'ok');

  const locateOne = async (m: MediaAsset): Promise<void> => {
    const ext = m.name.split('.').pop();
    const picked = await api().pickFile(`Locate ${m.name}`, ext ? [ext] : ['*']);
    if (!picked) return;
    setBusy(true);
    try {
      await api().relinkMedia(m.id, picked);
      toast(`Relinked ${m.name}`);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const scanFolder = async (): Promise<void> => {
    const folder = await api().pickFolder('Select folder to search for missing media');
    if (!folder) return;
    setBusy(true);
    try {
      const hits = await api().findRelinkCandidates(folder);
      if (!hits.length) {
        toast('No matching files found in that folder');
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
      toast(`Relinked ${ok} of ${hits.length} matched files`);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title="Relink missing media"
      width={560}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn primary" disabled={busy() || !missing().length} onClick={() => void scanFolder()}>
            <Icon name="FolderSearch" size={14} /> Search folder…
          </button>
          <button class="btn" onClick={props.onClose}>
            Close
          </button>
        </>
      }
    >
      <Show
        when={missing().length}
        fallback={
          <div class="muted" style={{ padding: '12px 0' }}>
            All media files are online.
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
                  Locate…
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
  const [preview] = createResource(time, (t) => api().exportFrame(t));
  const maxT = (): number => Math.max(1, duration());

  const saveFrame = async (): Promise<void> => {
    setBusy(true);
    try {
      await api().setCover(time(), null);
      toast('Project cover updated');
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const pickImage = async (): Promise<void> => {
    const path = await api().pickFile('Choose cover image', ['png', 'jpg', 'jpeg', 'webp']);
    if (!path) return;
    setBusy(true);
    try {
      await api().setCover(null, path);
      toast('Project cover updated from image');
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title="Edit project cover"
      width={540}
      onClose={props.onClose}
      footer={
        <>
          <button class="btn" disabled={busy()} onClick={() => void pickImage()}>
            <Icon name="Image" size={14} /> Import image…
          </button>
          <button class="btn primary" disabled={busy()} onClick={() => void saveFrame()}>
            Use this frame
          </button>
          <button class="btn" onClick={props.onClose}>
            Cancel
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
            {(src) => <img src={src()} alt="Cover preview" style={{ 'max-width': '100%', 'max-height': '100%' }} />}
          </Show>
        </div>
        <div style={{ display: 'flex', 'align-items': 'center', gap: '10px' }}>
          <input
            type="range"
            min={0}
            max={maxT()}
            value={time()}
            style={{ flex: 1 }}
            aria-label="Cover frame time"
            onInput={(e) => setTime(Number(e.currentTarget.value))}
          />
          <span class="mono muted">{formatTimecode(time(), fps())}</span>
        </div>
      </div>
    </Dialog>
  );
}

// ---------------------------------------------------------------- Voiceover recorder

export function VoiceoverDialog(props: { onClose: () => void }): JSX.Element {
  const [countdown, setCountdown] = createSignal(true);
  const [state, setState] = createSignal<'idle' | 'count' | 'recording'>('idle');
  const [countVal, setCountVal] = createSignal(3);
  const [elapsed, setElapsed] = createSignal(0);
  const [meters, setMeters] = createSignal<MeterLevels>({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
  let countTimer = 0;
  let elapsedTimer = 0;
  let startAt = 0;

  onMount(() => {
    const un = api().onMeters(setMeters);
    onCleanup(() => {
      un();
      window.clearInterval(countTimer);
      window.clearInterval(elapsedTimer);
      if (state() === 'recording') void api().stopRecording(playhead());
    });
  });

  const beginCapture = async (): Promise<void> => {
    try {
      await api().startRecording();
      startAt = performance.now();
      setState('recording');
      elapsedTimer = window.setInterval(() => setElapsed((performance.now() - startAt) / 1000), 100);
    } catch (e) {
      toast(String(e), 'error');
      setState('idle');
    }
  };

  const start = (): void => {
    if (countdown()) {
      setState('count');
      setCountVal(3);
      let rem = 3;
      countTimer = window.setInterval(() => {
        rem -= 1;
        if (rem <= 0) {
          window.clearInterval(countTimer);
          void beginCapture();
        } else {
          setCountVal(rem);
        }
      }, 1000);
    } else {
      void beginCapture();
    }
  };

  const stop = async (): Promise<void> => {
    window.clearInterval(countTimer);
    window.clearInterval(elapsedTimer);
    if (state() !== 'recording') {
      setState('idle');
      return;
    }
    setState('idle');
    try {
      const clipId = await api().stopRecording(playhead());
      if (clipId) {
        select([clipId]);
        toast('Voiceover added to timeline');
      }
      props.onClose();
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const levelPct = (): string => `${Math.min(100, Math.round(Math.max(meters().peakL, meters().peakR) * 100))}%`;

  return (
    <Dialog
      title="Record voiceover"
      width={400}
      onClose={() => {
        if (state() === 'recording') void stop();
        else props.onClose();
      }}
      footer={
        <>
          <Show
            when={state() === 'idle'}
            fallback={
              <button class="btn primary" onClick={() => void stop()}>
                <Icon name="Square" size={14} /> Stop
              </button>
            }
          >
            <button class="btn primary" onClick={start}>
              <Icon name="Mic" size={14} /> Record
            </button>
          </Show>
          <button class="btn" onClick={props.onClose}>
            Close
          </button>
        </>
      }
    >
      <div style={{ display: 'flex', 'flex-direction': 'column', gap: '14px', padding: '8px 0' }}>
        <Checkbox value={countdown()} onChange={setCountdown} label="3-second count-in" />
        <div style={{ 'text-align': 'center', 'font-size': '26px' }} class="mono">
          <Show when={state() === 'count'}>
            <span style={{ color: 'var(--accent)' }}>{countVal()}</span>
          </Show>
          <Show when={state() === 'recording'}>
            <span style={{ color: '#ff453a' }}>● {elapsed().toFixed(1)}s</span>
          </Show>
          <Show when={state() === 'idle'}>
            <span class="muted">Ready at {formatTimecode(playhead(), fps())}</span>
          </Show>
        </div>
        <div class="meter-row">
          <span class="mono">IN</span>
          <div class="meter-bar" style={{ height: '10px' }}>
            <div class="meter-fill" style={{ width: levelPct() }} />
          </div>
        </div>
      </div>
    </Dialog>
  );
}
