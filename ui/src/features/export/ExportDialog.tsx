import { Show, createEffect, createResource, createSignal, type JSX } from 'solid-js';
import { Checkbox, Dialog, Select } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { api } from '../../core/ipc';
import type {
  AudioFormat,
  Bitrate,
  Container,
  ExportSettings,
  Progress,
  Resolution,
  VideoCodec,
} from '../../core/ipc/model';
import { duration, fps, project } from '../../core/store/project';
import { playhead } from '../../core/store/playback';
import { setUi, toast, ui } from '../../core/store/ui';
import { FLICKS_PER_SECOND } from '../../core/time';
import { t } from '../../core/i18n';

const FPS = [
  { value: '24000/1001', label: '23.976' },
  { value: '24/1', label: '24' },
  { value: '25/1', label: '25' },
  { value: '30000/1001', label: '29.97' },
  { value: '30/1', label: '30' },
  { value: '50/1', label: '50' },
  { value: '60000/1001', label: '59.94' },
  { value: '60/1', label: '60' },
];

export function ExportDialog(props: { onClose: () => void }): JSX.Element {
  const [name, setName] = createSignal(project.name);
  const [folder, setFolder] = createSignal('~/Videos/Flickline/Exports');
  const [video, setVideo] = createSignal(true);
  const [audio, setAudio] = createSignal(true);
  const [res, setRes] = createSignal<Resolution>('1080p');
  const [rateKind, setRateKind] = createSignal<'lower' | 'recommended' | 'higher' | 'custom'>('recommended');
  const [kbps, setKbps] = createSignal(12000);
  const [mode, setMode] = createSignal<'cbr' | 'vbr'>('vbr');
  const [codec, setCodec] = createSignal<VideoCodec>('h264');
  const [container, setContainer] = createSignal<Container>('mp4');
  const initialFps = `${fps().num}/${fps().den}`;
  const [rate, setRate] = createSignal(FPS.some((f) => f.value === initialFps) ? initialFps : '30/1');
  const [afmt, setAfmt] = createSignal<AudioFormat>('aac');
  const [gif, setGif] = createSignal(false);
  const [gifFps, setGifFps] = createSignal(15);
  const [gifWidth, setGifWidth] = createSignal(480);
  const [progress, setProgress] = createSignal<Progress | null>(null);
  const [cancelling, setCancelling] = createSignal(false);
  const [done, setDone] = createSignal<string | null>(null);
  let runId = 0;
  let cancelRequested = false;
  const selectedRange = (): { start: number; duration: number } | null => {
    if (ui.exportSelectedOnly && ui.selection.length) {
      const clips = ui.selection.map((id) => project.clips[id]).filter((c): c is NonNullable<typeof c> => !!c);
      if (clips.length) {
        const start = Math.min(...clips.map((c) => c.start));
        const end = Math.max(...clips.map((c) => c.start + c.duration));
        if (end > start) return { start, duration: end - start };
      }
    }
    if (ui.inPoint !== null && ui.outPoint !== null && ui.outPoint > ui.inPoint)
      return { start: ui.inPoint, duration: ui.outPoint - ui.inPoint };
    return null;
  };
  const settings = (): ExportSettings => {
    const [n, d] = rate().split('/').map(Number);
    const bitrate: Bitrate =
      rateKind() === 'custom' ? { type: 'custom', kbps: kbps(), mode: mode() } : { type: rateKind() as 'lower' };
    return {
      name: name(),
      folder: folder(),
      video:
        !gif() && video()
          ? { resolution: res(), bitrate, codec: codec(), container: container(), fps: { num: n ?? 30, den: d ?? 1 } }
          : null,
      audio: !gif() && audio() ? { format: afmt(), sampleRate: 48000, bitrateKbps: 192 } : null,
      gif: gif() ? { fps: gifFps(), width: gifWidth() } : null,
      range: selectedRange(),
      hwEncode: true,
    };
  };
  const [estimate] = createResource(settings, (s) => api().estimateExport(s));
  const [cover] = createResource(() => api().exportFrame(playhead()));
  createEffect(() => {
    if (codec() === 'prores') setContainer('mov');
    if (codec() === 'vp9') setContainer('webm');
  });
  const start = async (): Promise<void> => {
    if (progress() || cancelling()) return;
    const run = ++runId;
    cancelRequested = false;
    setDone(null);
    setCancelling(false);
    setProgress({ percent: 0, fps: 0, etaSecs: 0, frame: 0, total: 0, stage: 'starting' });
    try {
      const r = await api().startExport(settings(), (p) => {
        if (run === runId && !cancelRequested) setProgress(p);
      });
      if (run !== runId) return;
      setDone(r.path);
      toast(`Exported ${r.path} (${r.realtimeFactor.toFixed(1)}× realtime, ${r.encoder})`);
    } catch (e) {
      if (run !== runId) return;
      const msg = String(e);
      const wasCancelling = cancelRequested;
      if (wasCancelling || msg.toLowerCase().includes('cancelled')) {
        toast('Export cancelled');
      } else {
        toast(msg, 'error');
      }
      if (!wasCancelling) {
        setProgress(null);
        setCancelling(false);
      }
    }
  };
  const cancel = async (): Promise<void> => {
    if (!progress() || done() || cancelling()) return;
    const run = runId;
    cancelRequested = true;
    setCancelling(true);
    setProgress((p) => (p ? { ...p, stage: 'cancelling' } : p));
    try {
      await api().cancelExport();
    } finally {
      if (run === runId) {
        cancelRequested = false;
        setProgress(null);
        setCancelling(false);
      }
    }
  };
  const secs = (): number => (selectedRange()?.duration ?? duration()) / FLICKS_PER_SECOND;
  return (
    <Dialog
      title={t('export')}
      width={760}
      onClose={() => {
        if (progress() && !done()) void api().cancelExport();
        props.onClose();
      }}
      footer={
        <>
          <span class="muted" style={{ 'margin-right': 'auto' }}>
            <Icon name="Film" size={13} /> Duration: {Math.round(secs())}s | Size: about{' '}
            {Math.max(1, Math.round((estimate() ?? 0) / 1e6))} MB
          </span>
          <Show when={!progress() && !cancelling()}>
            <button class="btn primary" onClick={() => void start()} disabled={!video() && !audio() && !gif()}>
              {t('export')}
            </button>
          </Show>
          <Show when={done()}>
            {(path) => (
              <>
                <button class="btn" onClick={() => void api().revealInFolder(path())}>
                  <Icon name="FolderOpen" size={14} /> Open folder
                </button>
                <button class="btn primary" onClick={() => void api().openPath(path())}>
                  <Icon name="Play" size={14} /> Play
                </button>
              </>
            )}
          </Show>
          <Show
            when={progress() && !done()}
            fallback={
              <button class="btn" onClick={props.onClose}>
                {done() ? 'Close' : t('cancel')}
              </button>
            }
          >
            <button class="btn" disabled={cancelling()} onClick={() => void cancel()}>
              {cancelling() ? 'Cancelling…' : t('cancel')}
            </button>
          </Show>
        </>
      }
    >
      <div class="export-grid">
        <div>
          <div class="export-cover">
            <Show when={cover()} fallback={<Icon name="Image" size={28} />}>
              {(src) => <img src={src()} alt="Cover" />}
            </Show>
          </div>
          <button class="btn" style={{ width: '100%', 'margin-top': '8px' }} onClick={() => setUi('dialog', 'cover')}>
            <Icon name="Pencil" size={13} /> Edit cover
          </button>
          <Show when={progress()}>
            {(p) => (
              <div style={{ 'margin-top': '14px' }}>
                <div class="progress">
                  <div style={{ width: `${p().percent}%` }} />
                </div>
                <div class="muted" style={{ 'margin-top': '6px', 'font-size': '11.5px' }}>
                  {done()
                    ? `Saved to ${done()}`
                    : `${p().percent.toFixed(0)}% · ${p().fps.toFixed(0)} fps · ETA ${p().etaSecs.toFixed(0)}s · ${p().stage}`}
                </div>
              </div>
            )}
          </Show>
        </div>
        <div class="form">
          <div class="frow">
            <span>Name</span>
            <input
              class="field"
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
          </div>
          <div class="frow">
            <span>Export to</span>
            <div style={{ display: 'flex', gap: '6px', flex: 1 }}>
              <input
                class="field"
                style={{ flex: 1 }}
                value={folder()}
                onInput={(e) => setFolder(e.currentTarget.value)}
                onKeyDown={(e) => e.stopPropagation()}
              />
              <button
                class="icon-btn"
                title="Choose export folder"
                aria-label="Choose export folder"
                onClick={() =>
                  void api()
                    .pickFolder('Choose export folder')
                    .then((p) => p && setFolder(p))
                }
              >
                <Icon name="FolderOpen" size={15} />
              </button>
            </div>
          </div>
          <Checkbox value={gif()} onChange={setGif} label="Export as animated GIF" />
          <Show when={gif()}>
            <div class="frow">
              <span>GIF width</span>
              <Select
                value={String(gifWidth())}
                onChange={(v) => setGifWidth(Number(v))}
                options={[
                  { value: '320', label: '320 px' },
                  { value: '480', label: '480 px' },
                  { value: '640', label: '640 px' },
                  { value: '720', label: '720 px' },
                ]}
              />
            </div>
            <div class="frow">
              <span>GIF frame rate</span>
              <Select
                value={String(gifFps())}
                onChange={(v) => setGifFps(Number(v))}
                options={[
                  { value: '10', label: '10 fps' },
                  { value: '15', label: '15 fps' },
                  { value: '20', label: '20 fps' },
                  { value: '24', label: '24 fps' },
                  { value: '30', label: '30 fps' },
                ]}
              />
            </div>
          </Show>
          <Show when={!gif()}>
            <Checkbox value={video()} onChange={setVideo} label="Video" />
            <Show when={video()}>
              <div class="frow">
                <span>Resolution</span>
                <Select<Resolution>
                  value={res()}
                  onChange={setRes}
                  options={(['480p', '720p', '1080p', '2k', '4k'] as Resolution[]).map((r) => ({
                    value: r,
                    label: r.toUpperCase(),
                  }))}
                />
              </div>
              <div class="frow">
                <span>Bit rate</span>
                <Select
                  value={rateKind()}
                  onChange={setRateKind}
                  options={[
                    { value: 'lower', label: 'Lower' },
                    { value: 'recommended', label: 'Recommended' },
                    { value: 'higher', label: 'Higher' },
                    { value: 'custom', label: 'Custom' },
                  ]}
                />
              </div>
              <Show when={rateKind() === 'custom'}>
                <div class="frow">
                  <span />
                  <div style={{ display: 'flex', gap: '8px', 'align-items': 'center' }}>
                    <input
                      class="field"
                      type="number"
                      value={kbps()}
                      onInput={(e) => setKbps(Number(e.currentTarget.value))}
                      style={{ width: '100px' }}
                    />{' '}
                    Kbps
                    <Select
                      value={mode()}
                      onChange={setMode}
                      options={[
                        { value: 'cbr', label: 'CBR (constant)' },
                        { value: 'vbr', label: 'VBR (variable)' },
                      ]}
                    />
                  </div>
                </div>
              </Show>
              <div class="frow">
                <span>Codec</span>
                <Select<VideoCodec>
                  value={codec()}
                  onChange={setCodec}
                  options={[
                    { value: 'h264', label: 'H.264' },
                    { value: 'hevc', label: 'HEVC' },
                    { value: 'av1', label: 'AV1' },
                    { value: 'prores', label: 'ProRes 422 HQ' },
                    { value: 'vp9', label: 'VP9' },
                  ]}
                />
              </div>
              <div class="frow">
                <span>Format</span>
                <Select<Container>
                  value={container()}
                  onChange={setContainer}
                  options={[
                    { value: 'mp4', label: 'mp4' },
                    { value: 'mov', label: 'mov' },
                    { value: 'webm', label: 'webm' },
                  ]}
                />
              </div>
              <div class="frow">
                <span>Frame rate</span>
                <Select value={rate()} onChange={setRate} options={FPS} />
              </div>
              <div class="frow">
                <span>Color space</span>
                <span class="muted">Rec. 709 SDR</span>
              </div>
            </Show>
            <Checkbox value={audio()} onChange={setAudio} label="Audio" />
            <Show when={audio()}>
              <div class="frow">
                <span>Format</span>
                <Select<AudioFormat>
                  value={afmt()}
                  onChange={setAfmt}
                  options={[
                    { value: 'aac', label: 'AAC' },
                    { value: 'mp3', label: 'MP3' },
                    { value: 'wav', label: 'WAV' },
                    { value: 'flac', label: 'FLAC' },
                  ]}
                />
              </div>
            </Show>
          </Show>
          <Show when={selectedRange()}>
            <div class="muted">
              {ui.exportSelectedOnly ? 'Exporting selected clips range only.' : 'Exporting the in/out range only.'}
            </div>
          </Show>
        </div>
      </div>
    </Dialog>
  );
}
