// Below the canvas: scrub bar, time, transport buttons and view options.
import { For, Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { MeterLevels } from '../../core/ipc/backend';
import type { AspectPreset, MediaAsset } from '../../core/ipc/model';
import { pause, run, seekMonitor, stepFrames, togglePlay } from '../../core/actions';
import { mediaDuration } from '../../core/clips';
import { monitorFps } from '../../core/source';
import { SourceBar, SourceMarks } from './SourceBar';
import { dragPointer } from '../../core/pointer';
import { monitorTime, playing } from '../../core/store/playback';
import { duration, project } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { t } from '../../core/i18n';
import { formatTimecode, parseTimecode } from '../../core/time';

const RATIOS: { id: AspectPreset; label: string }[] = [
  { id: 'original', label: t('Original') },
  { id: '16:9', label: '16:9' },
  { id: '9:16', label: '9:16' },
  { id: '1:1', label: '1:1' },
  { id: '4:3', label: '4:3' },
  { id: '3:4', label: '3:4' },
  { id: '21:9', label: '21:9' },
  { id: '2.35:1', label: '2.35:1' },
  { id: '2:1', label: '2:1' },
  { id: '1.85:1', label: '1.85:1' },
];

const RATIO_VALUE: Record<string, number> = {
  '16:9': 16 / 9,
  '9:16': 9 / 16,
  '1:1': 1,
  '4:3': 4 / 3,
  '3:4': 3 / 4,
  '21:9': 21 / 9,
  '2.35:1': 2.35,
  '2:1': 2,
  '1.85:1': 1.85,
};

export function activeRatioLabel(): string {
  const preset = project.settings?.canvas.preset ?? 'original';
  return RATIOS.find((r) => r.id === preset)?.label ?? preset;
}

export function TransportBar(props: {
  source: MediaAsset | undefined;
  zoom: number;
  panned: boolean;
  onZoom: (z: number) => void;
  onFit: () => void;
}): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [meters, setMeters] = createSignal<MeterLevels>({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
  const [tcEdit, setTcEdit] = createSignal(false);
  onMount(() => onCleanup(api().onMeters(setMeters)));
  const ratioMenu = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left - 60,
      y: r.top - 340,
      items: RATIOS.map((x) => ({
        label: x.label,
        checked: project.settings?.canvas.preset === x.id,
        action: () => {
          const s = project.settings;
          if (!s) return;
          const short = Math.min(s.canvas.width, s.canvas.height);
          const rv = RATIO_VALUE[x.id];
          const even = (n: number): number => Math.round(n / 2) * 2;
          const size = rv
            ? rv >= 1
              ? { width: even(short * rv), height: short }
              : { width: short, height: even(short / rv) }
            : { width: s.canvas.width, height: s.canvas.height };
          void run({ type: 'setProjectSettings', settings: { ...s, canvas: { ...size, preset: x.id } } });
        },
      })),
    });
  };

  const totalDur = (): number => (props.source ? mediaDuration(props.source) : duration());
  const scrubPct = (): number => {
    const d = totalDur();
    return d > 0 ? Math.max(0, Math.min(1, monitorTime() / d)) : 0;
  };
  const onScrubDown = (e: PointerEvent): void => {
    const d = totalDur();
    if (d <= 0) return;
    const bar = e.currentTarget as HTMLElement;
    if (playing()) pause();
    const update = (clientX: number, scrub: boolean): void => {
      const r = bar.getBoundingClientRect();
      const frac = Math.max(0, Math.min(1, (clientX - r.left) / Math.max(1, r.width)));
      seekMonitor(Math.round(frac * d), scrub);
    };
    update(e.clientX, true);
    const end = (ev: PointerEvent): void => update(ev.clientX, false);
    dragPointer(bar, e, { move: (ev) => update(ev.clientX, true), up: end, cancel: end });
  };

  const zoomMenu = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left,
      y: r.top - 175,
      items: [
        { label: t('Fit'), checked: props.zoom === 1 && !props.panned, action: props.onFit },
        { label: '50%', checked: Math.abs(props.zoom - 0.5) < 0.01, action: () => props.onZoom(0.5) },
        { label: '100%', checked: Math.abs(props.zoom - 1) < 0.01, action: () => props.onZoom(1) },
        { label: '150%', checked: Math.abs(props.zoom - 1.5) < 0.01, action: () => props.onZoom(1.5) },
        { label: '200%', checked: Math.abs(props.zoom - 2) < 0.01, action: () => props.onZoom(2) },
      ],
    });
  };

  const meterBars = (level: number): number => Math.min(5, Math.max(0, Math.round(Math.pow(level, 0.55) * 5)));

  return (
    <>
      <div class="pscrub" onPointerDown={onScrubDown} title={t('Scrub playback')}>
        <div class="pscrub-ticks" />
        <div class="pscrub-fill" style={{ width: `${scrubPct() * 100}%` }} />
        <div class="pscrub-head" style={{ left: `${scrubPct() * 100}%` }} />
        <Show when={props.source}>{(a) => <SourceMarks asset={a()} />}</Show>
      </div>
      <Show when={props.source}>{(a) => <SourceBar asset={a()} />}</Show>
      <div class="pfooter">
        <div class="pleft">
          <Show
            when={tcEdit()}
            fallback={
              <span class="tc cur mono" title={t('Click to type a timecode')} onClick={() => setTcEdit(true)}>
                {formatTimecode(monitorTime(), monitorFps())}
              </span>
            }
          >
            <input
              class="tc-input mono"
              ref={(el) => setTimeout(() => el.select(), 0)}
              value={formatTimecode(monitorTime(), monitorFps())}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === 'Enter') {
                  const v = parseTimecode(e.currentTarget.value, monitorFps());
                  if (v !== null) seekMonitor(v);
                  setTcEdit(false);
                } else if (e.key === 'Escape') setTcEdit(false);
              }}
              onBlur={() => setTcEdit(false)}
            />
          </Show>
          <span class="tc-sep muted">/</span>
          <span class="tc mono muted">{formatTimecode(totalDur(), monitorFps())}</span>
          <div class="pmeters" title={t('Audio output level')}>
            <div class="pmeter-col">
              <For each={[4, 3, 2, 1, 0]}>
                {(idx) => (
                  <span
                    class={`seg ${idx < meterBars(meters().peakL) ? (idx >= 4 ? 'hot' : idx >= 3 ? 'warn' : 'on') : ''}`}
                  />
                )}
              </For>
            </div>
            <div class="pmeter-col">
              <For each={[4, 3, 2, 1, 0]}>
                {(idx) => (
                  <span
                    class={`seg ${idx < meterBars(meters().peakR) ? (idx >= 4 ? 'hot' : idx >= 3 ? 'warn' : 'on') : ''}`}
                  />
                )}
              </For>
            </div>
          </div>
        </div>
        <div class="pcenter">
          <button
            class="icon-btn"
            aria-label={t('Previous frame')}
            title={t('Previous frame (Left)')}
            onClick={() => stepFrames(-1)}
          >
            <Icon name="SkipBack" size={14} />
          </button>
          <button
            class="icon-btn play-btn"
            aria-label={playing() ? t('Pause') : t('Play')}
            title={t('Play / Pause (Space)')}
            onClick={togglePlay}
          >
            <Icon name={playing() ? 'Pause' : 'Play'} size={17} />
          </button>
          <button
            class="icon-btn"
            aria-label={t('Next frame')}
            title={t('Next frame (Right)')}
            onClick={() => stepFrames(1)}
          >
            <Icon name="SkipForward" size={14} />
          </button>
        </div>
        <div class="pright">
          <button
            class="chip"
            title={t('Preview quality')}
            onClick={() =>
              setUi('quality', ui.quality === 'full' ? 'half' : ui.quality === 'half' ? 'quarter' : 'full')
            }
          >
            {ui.quality === 'full' ? t('Full') : ui.quality === 'half' ? t('Half') : '¼'}
          </button>
          <button class="chip mono" title={t('Preview zoom')} onClick={zoomMenu}>
            {props.zoom === 1 ? t('Fit') : `${Math.round(props.zoom * 100)}%`}
          </button>
          <button class="chip" title={t('Canvas aspect ratio')} onClick={ratioMenu}>
            {activeRatioLabel()}
          </button>
          <button
            class={`icon-btn ${ui.gridOverlay ? 'active' : ''}`}
            aria-label={t('Grid')}
            title={t('Grid (rule of thirds)')}
            onClick={() => setUi('gridOverlay', !ui.gridOverlay)}
          >
            <Icon name="Grid3x3" size={15} />
          </button>
          <button
            class="icon-btn"
            aria-label={t('Fullscreen')}
            title={t('Fullscreen (Ctrl+Shift+F)')}
            onClick={() => setUi('fullscreen', !ui.fullscreen)}
          >
            <Icon name={ui.fullscreen ? 'Minimize2' : 'Maximize2'} size={15} />
          </button>
        </div>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </>
  );
}
