import { For, Index, Show, createEffect, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { Section, Select, Tabs, Toggle, Checkbox } from '../../components/Controls';
import { PropertyRow } from '../../components/PropertyRow';
import { Slider } from '../../components/Slider';
import { NumberField } from '../../components/NumberField';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { CustomAsset, MeterLevels } from '../../core/ipc/backend';
import type {
  AnimKind,
  BlendMode,
  Clip,
  ClipAnimations,
  EffectInstance,
  MaskShape,
  Speed,
  SpeedPoint,
  Stabilize,
  VoicePreset,
} from '../../core/ipc/model';
import { project } from '../../core/store/project';
import { jobRunning, jobStarted, jobs } from '../../core/store/jobs';
import { setUi, toast, ui } from '../../core/store/ui';
import { catalog } from '../../core/catalog';
import { getPath, setProp } from '../../core/props';
import { playhead } from '../../core/store/playback';
import { capitalize, rafThrottle } from '../../core/util';
import { FLICKS_PER_SECOND, formatTimecode, secondsToFlicks } from '../../core/time';
import { fps } from '../../core/store/project';
import { AnimRow, BoolRow, ColorRow, NumRow, ScaleRow, SelectRow, Vec2Row, gesture } from './rows';
import { FontPicker } from './FontPicker';

const vis = 'kind.visual';
const canvasW = (): number => project.settings?.canvas.width ?? 1920;
const canvasH = (): number => project.settings?.canvas.height ?? 1080;

/**
 * Fraction of the canvas covered by the clip at scale 1 ("fit"), mirroring
 * `cl_model::eval::fit_base_size` (crop and 90° rotation aware). Non-media
 * layers report a full-canvas fit.
 */
export function fitFraction(c: Clip): { w: number; h: number } {
  const k = c.kind;
  if (k.type !== 'media') return { w: 1, h: 1 };
  const info = project.media[k.media]?.info;
  if (!info?.width || !info.height) return { w: 1, h: 1 };
  let w = info.width * k.visual.crop.rect.w;
  let h = info.height * k.visual.crop.rect.h;
  if ((k.visual.rotate90 + Math.round((info.rotation ?? 0) / 90)) % 2 === 1) [w, h] = [h, w];
  const ma = w / h;
  const ca = canvasW() / canvasH();
  return ma >= ca ? { w: 1, h: ca / ma } : { w: ma / ca, h: 1 };
}

export function TransformPanel(props: { clip: Clip }): JSX.Element {
  const scale = (): { x: number; y: number } =>
    (getPath(props.clip, `${vis}.scale.base`) as { x: number; y: number } | undefined) ?? { x: 1, y: 1 };
  /** Aligns an edge/centre to the canvas; `x`/`y` are -1 (left/top), 0 (centre), 1 (right/bottom). */
  const align = (x: -1 | 0 | 1 | null, y: -1 | 0 | 1 | null): void => {
    const v = getPath(props.clip, `${vis}.position.base`) as { x: number; y: number };
    const f = fitFraction(props.clip);
    const s = scale();
    const nx = x === null ? v.x : x * (1 - f.w * Math.abs(s.x));
    const ny = y === null ? v.y : y * (1 - f.h * Math.abs(s.y));
    void setProp(props.clip, `${vis}.position.base`, { x: nx, y: ny });
  };
  const fill = (): void => {
    const f = fitFraction(props.clip);
    const k = 1 / Math.min(f.w, f.h);
    void setProp(props.clip, vis, { scale: { base: { x: k, y: k } }, position: { base: { x: 0, y: 0 } } });
  };
  const btn = (icon: IconName, label: string, f: () => void): JSX.Element => (
    <button class="icon-btn" title={label} aria-label={label} onClick={f}>
      <Icon name={icon} size={15} />
    </button>
  );
  return (
    <Section title="Transform">
      <ScaleRow
        clip={props.clip}
        path={`${vis}.scale`}
        uniform={(getPath(props.clip, `${vis}.uniformScale`) as boolean | undefined) ?? true}
      />
      <BoolRow clip={props.clip} path={`${vis}.uniformScale`} label="Uniform scale" />
      <Vec2Row clip={props.clip} path={`${vis}.position`} label="Position" kx={canvasW() / 2} ky={canvasH() / 2} />
      <AnimRow
        clip={props.clip}
        path={`${vis}.rotation`}
        label="Rotate"
        min={-360}
        max={360}
        unit="°"
        step={0.1}
        decimals={1}
      />
      <div class="align-row">
        {btn('AlignStartVertical', 'Align left', () => align(-1, null))}
        {btn('AlignCenterVertical', 'Center horizontally', () => align(0, null))}
        {btn('AlignEndVertical', 'Align right', () => align(1, null))}
        {btn('AlignStartHorizontal', 'Align top', () => align(null, -1))}
        {btn('AlignCenterHorizontal', 'Center vertically', () => align(null, 0))}
        {btn('AlignEndHorizontal', 'Align bottom', () => align(null, 1))}
        {btn(
          'Minimize',
          'Fit',
          () => void setProp(props.clip, vis, { scale: { base: { x: 1, y: 1 } }, position: { base: { x: 0, y: 0 } } }),
        )}
        {btn('Maximize', 'Fill', fill)}
      </div>
      <div class="align-row">
        {btn('FlipHorizontal2', 'Mirror', () => void A.mirror())}
        {btn(
          'FlipVertical2',
          'Flip vertically',
          () => void setProp(props.clip, `${vis}.flipV`, !getPath(props.clip, `${vis}.flipV`)),
        )}
        {btn('RotateCw', 'Rotate 90°', () => void A.rotate90())}
        {btn('Crop', 'Crop', () => setUi('dialog', 'crop'))}
      </div>
    </Section>
  );
}

export function BlendPanel(props: { clip: Clip }): JSX.Element {
  const modes = catalog.blendModes.map((m) => ({ value: m, label: capitalize(m.replace(/([A-Z])/g, ' $1')) }));
  const active = (): boolean => {
    const mode = getPath(props.clip, `${vis}.blendMode`) as BlendMode | undefined;
    const op = getPath(props.clip, `${vis}.opacity`) as { base: number; keyframes?: unknown[] } | undefined;
    return (mode ?? 'normal') !== 'normal' || (op?.base ?? 1) < 1 || !!op?.keyframes?.length;
  };
  return (
    <Section
      title="Blend"
      enabled={active()}
      onToggle={(on) =>
        !on && void setProp(props.clip, vis, { blendMode: 'normal', opacity: { base: 1, keyframes: [] } })
      }
    >
      <SelectRow clip={props.clip} path={`${vis}.blendMode`} label="Mode" options={modes} />
      <AnimRow clip={props.clip} path={`${vis}.opacity`} label="Opacity" min={0} max={100} unit="%" k={100} def={100} />
    </Section>
  );
}

/**
 * Motion blur along the layer's own movement (keyframes and animations).
 * Stored as a shutter fraction of one frame; shown as a shutter angle.
 */
export function MotionBlurPanel(props: { clip: Clip }): JSX.Element {
  const path = `${vis}.motionBlur`;
  const value = (): number => (getPath(props.clip, path) as number | undefined) ?? 0;
  return (
    <Section title="Motion blur" enabled={value() > 0} onToggle={(on) => void setProp(props.clip, path, on ? 0.5 : 0)}>
      <NumRow clip={props.clip} path={path} label="Shutter angle" min={0} max={720} unit="°" k={360} def={0.5} />
      <PropertyRow label="Presets" inline>
        <div class="seg-mini">
          <For
            each={[
              { label: 'Subtle', v: 0.25 },
              { label: 'Film 180°', v: 0.5 },
              { label: 'Strong', v: 1 },
              { label: 'Smear', v: 2 },
            ]}
          >
            {(p) => (
              <button
                class="btn sm"
                classList={{ primary: Math.abs(value() - p.v) < 1e-3 }}
                onClick={() => void setProp(props.clip, path, p.v)}
              >
                {p.label}
              </button>
            )}
          </For>
        </div>
      </PropertyRow>
      <p class="hint muted">
        Blurs the clip along its movement — keyframed position, scale, rotation and in/out animations.
      </p>
    </Section>
  );
}

export function CanvasPanel(): JSX.Element {
  const s = (): typeof project.settings => project.settings;
  const set = (bg: NonNullable<typeof project.settings>['background']): void => {
    const cur = s();
    if (cur) void A.run({ type: 'setProjectSettings', settings: { ...cur, background: bg } }, true);
  };
  const blur = gesture(
    () => 'Canvas blur',
    (v: number) => set({ type: 'blur', amount: v }),
  );
  const blurAmount = (): number => {
    const bg = s()?.background;
    return bg?.type === 'blur' ? bg.amount : 2;
  };
  return (
    <Section title="Canvas" open={false}>
      <PropertyRow label="Background" inline>
        <Select
          value={s()?.background.type ?? 'color'}
          options={[
            { value: 'color', label: 'Color' },
            { value: 'blur', label: 'Blur' },
          ]}
          onChange={(v) =>
            set(v === 'blur' ? { type: 'blur', amount: 2 } : { type: 'color', color: { r: 0, g: 0, b: 0, a: 1 } })
          }
        />
      </PropertyRow>
      <Show when={s()?.background.type === 'blur'}>
        <PropertyRow label="Blur level" inline>
          <Slider
            value={blurAmount()}
            min={1}
            max={4}
            step={1}
            onInput={blur.send}
            onStart={blur.start}
            onEnd={blur.end}
            aria-label="Blur level"
          />
        </PropertyRow>
      </Show>
    </Section>
  );
}

const MASKS: { id: MaskShape | null; icon: IconName; label: string }[] = [
  { id: null, icon: 'Ban', label: 'None' },
  { id: 'linear', icon: 'Minus', label: 'Split' },
  { id: 'mirror', icon: 'Columns2', label: 'Mirror' },
  { id: 'circle', icon: 'Circle', label: 'Circle' },
  { id: 'rectangle', icon: 'Square', label: 'Rectangle' },
  { id: 'heart', icon: 'Heart', label: 'Heart' },
  { id: 'star', icon: 'Star', label: 'Star' },
];

export function MaskPanel(props: { clip: Clip }): JSX.Element {
  const mask = (): { shape: MaskShape; invert: boolean } | null =>
    getPath(props.clip, 'kind.mask') as { shape: MaskShape; invert: boolean } | null;
  const setShape = (shape: MaskShape | null): void => {
    if (!shape) return void setProp(props.clip, 'kind.mask', null);
    const z = (v: number): { base: number } => ({ base: v });
    void setProp(props.clip, 'kind.mask', {
      shape,
      center: { base: { x: 0, y: 0 } },
      size: { base: { x: 0.5, y: 0.5 } },
      rotation: z(0),
      feather: z(0),
      roundness: z(0),
      invert: mask()?.invert ?? false,
    });
  };
  return (
    <div>
      <div class="shape-grid">
        <For each={MASKS}>
          {(m) => (
            <button class={`shape ${(mask()?.shape ?? null) === m.id ? 'active' : ''}`} onClick={() => setShape(m.id)}>
              <Icon name={m.icon} size={20} />
              <span>{m.label}</span>
            </button>
          )}
        </For>
      </div>
      <Show when={mask()}>
        <Vec2Row clip={props.clip} path="kind.mask.center" label="Position" kx={100} ky={100} unit="%" />
        <Vec2Row
          clip={props.clip}
          path="kind.mask.size"
          label="Size"
          kx={100}
          ky={100}
          labels={['W', 'H']}
          unit="%"
          def={{ x: 0.5, y: 0.5 }}
        />
        <AnimRow clip={props.clip} path="kind.mask.rotation" label="Rotation" min={-180} max={180} unit="°" />
        <AnimRow clip={props.clip} path="kind.mask.feather" label="Feather" min={0} max={100} />
        <Show when={mask()?.shape === 'rectangle'}>
          <AnimRow clip={props.clip} path="kind.mask.roundness" label="Round corners" min={0} max={100} />
        </Show>
        <BoolRow clip={props.clip} path="kind.mask.invert" label="Invert" />
      </Show>
    </div>
  );
}

/** Video stabilization: one-time motion analysis per file, then live settings. */
export function StabilizePanel(props: { clip: Clip }): JSX.Element {
  const st = (): Stabilize | null => (getPath(props.clip, 'kind.stabilize') as Stabilize | null | undefined) ?? null;
  const mediaId = (): string => (props.clip.kind.type === 'media' ? props.clip.kind.media : '');
  const analyzed = (): boolean => !!project.media[mediaId()]?.proxy?.motion;
  const jobId = (): string => `stab-${mediaId()}`;
  const running = (): boolean => jobRunning(jobId());
  const pct = (): number => Math.round((jobs[jobId()]?.progress ?? 0) * 100);
  const analyze = (): void => {
    jobStarted(jobId(), 'stabilize', mediaId());
    api().analyzeMotion(mediaId());
  };
  const toggle = (on: boolean): void => {
    void setProp(
      props.clip,
      'kind.stabilize',
      on ? { enabled: true, strength: 0.6, tripod: false, autoZoom: true } : null,
    );
    if (on && !analyzed() && !running()) analyze();
  };
  return (
    <Section title="Stabilize" enabled={!!st()} onToggle={toggle}>
      <Show when={st()} fallback={<div class="hint">Remove camera shake from handheld footage.</div>}>
        <Show when={running()}>
          <div class="job-row">
            <div class="progress">
              <div style={{ width: `${pct()}%` }} />
            </div>
            <span class="muted mono">{pct()}%</span>
            <button class="btn ghost sm" onClick={() => api().cancelJob(jobId())}>
              Cancel
            </button>
          </div>
          <div class="hint">Analyzing camera motion. This runs once per video file.</div>
        </Show>
        <Show when={!analyzed() && !running()}>
          <div class="job-row">
            <span class="muted" style={{ flex: 1 }}>
              Motion not analyzed
            </span>
            <button class="btn sm" onClick={analyze}>
              Analyze
            </button>
          </div>
        </Show>
        <BoolRow clip={props.clip} path="kind.stabilize.tripod" label="Lock camera (tripod)" />
        <Show when={!st()?.tripod}>
          <NumRow
            clip={props.clip}
            path="kind.stabilize.strength"
            label="Smoothness"
            min={0}
            max={1}
            k={100}
            unit="%"
          />
        </Show>
        <BoolRow clip={props.clip} path="kind.stabilize.autoZoom" label="Auto crop edges" />
      </Show>
    </Section>
  );
}

export function CutoutPanel(props: { clip: Clip }): JSX.Element {
  const ck = (): unknown => getPath(props.clip, 'kind.chromaKey');
  return (
    <Section
      title="Chroma key"
      enabled={!!ck()}
      onToggle={(v) =>
        void setProp(
          props.clip,
          'kind.chromaKey',
          v
            ? {
                color: { r: 0, g: 1, b: 0, a: 1 },
                intensity: 30,
                shadow: 0,
                edgeFeather: 10,
                spill: 30,
                viewMatte: false,
              }
            : null,
        )
      }
    >
      <Show
        when={ck()}
        fallback={<div class="hint">Remove a solid background color (green screen). Turn on to pick a key color.</div>}
      >
        <div style={{ display: 'flex', 'align-items': 'center', gap: '4px' }}>
          <div style={{ flex: 1 }}>
            <ColorRow clip={props.clip} path="kind.chromaKey.color" label="Key color" />
          </div>
          <button
            class={`icon-btn ${ui.eyedropperActive ? 'active' : ''}`}
            style={{ 'margin-right': '10px' }}
            title="Pick key color from Player"
            aria-label="Pick key color from Player"
            onClick={() => setUi('eyedropperActive', !ui.eyedropperActive)}
          >
            <Icon name="Pipette" size={15} />
          </button>
        </div>
        <NumRow clip={props.clip} path="kind.chromaKey.intensity" label="Intensity" min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.shadow" label="Shadow" min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.edgeFeather" label="Edge feather" min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.spill" label="Spill removal" min={0} max={100} />
        <BoolRow clip={props.clip} path="kind.chromaKey.viewMatte" label="View matte" />
      </Show>
    </Section>
  );
}

export function AudioPanel(props: { clip: Clip }): JSX.Element {
  const a = 'kind.audio';
  const norm = (): number | null => getPath(props.clip, `${a}.normalize`) as number | null;
  const measured = (): number | null => getPath(props.clip, `${a}.measuredLufs`) as number | null;
  const beats = (): number[] => (getPath(props.clip, `${a}.beats`) as number[] | undefined) ?? [];
  const [busyLoud, setBusyLoud] = createSignal(false);
  const [busyBeats, setBusyBeats] = createSignal(false);
  const [sensitivity, setSensitivity] = createSignal(0.5);
  const [bpm, setBpm] = createSignal<number | null>(null);
  const [meters, setMeters] = createSignal<MeterLevels>({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
  onMount(() => {
    const un = api().onMeters(setMeters);
    onCleanup(un);
  });
  const measureNow = async (): Promise<void> => {
    setBusyLoud(true);
    try {
      const lufs = await api().measureLoudness(props.clip.id);
      toast(`Measured ${lufs.toFixed(1)} LUFS`);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusyLoud(false);
    }
  };
  const detectNow = async (): Promise<void> => {
    setBusyBeats(true);
    try {
      const r = await api().detectBeats(props.clip.id, sensitivity());
      setBpm(r.bpm);
      toast(`Detected ${r.onsets.length} beats${r.bpm ? ` (${Math.round(r.bpm)} BPM)` : ''}`);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusyBeats(false);
    }
  };
  const pct = (v: number): string => `${Math.min(100, Math.max(0, Math.round(v * 100)))}%`;
  return (
    <>
      <Section title="Basic">
        <AnimRow
          clip={props.clip}
          path={`${a}.volumeDb`}
          label="Volume"
          min={-60}
          max={20}
          unit="dB"
          step={0.1}
          decimals={1}
        />
        <NumRow
          clip={props.clip}
          path={`${a}.fadeIn`}
          label="Fade in"
          min={0}
          max={10}
          step={0.1}
          unit="s"
          k={1 / FLICKS_PER_SECOND}
          decimals={1}
        />
        <NumRow
          clip={props.clip}
          path={`${a}.fadeOut`}
          label="Fade out"
          min={0}
          max={10}
          step={0.1}
          unit="s"
          k={1 / FLICKS_PER_SECOND}
          decimals={1}
        />
        <AnimRow clip={props.clip} path={`${a}.pan`} label="Pan" min={-100} max={100} k={100} />
        <div class="meter-box" aria-label="Master audio meters">
          <div class="meter-row">
            <span class="mono">L</span>
            <div class="meter-bar">
              <div class="meter-fill" style={{ width: pct(meters().peakL) }} />
            </div>
          </div>
          <div class="meter-row">
            <span class="mono">R</span>
            <div class="meter-bar">
              <div class="meter-fill" style={{ width: pct(meters().peakR) }} />
            </div>
          </div>
        </div>
      </Section>
      <Section
        title="Normalize loudness"
        enabled={norm() !== null}
        onToggle={(v) => {
          void setProp(props.clip, `${a}.normalize`, v ? -14 : null);
          if (v && measured() === null) void measureNow();
        }}
      >
        <div class="hint">
          Normalize the loudness of the selected clip to a target level (EBU R128).
          <Show when={measured() !== null}>
            {' '}
            Measured: <strong class="mono">{measured()?.toFixed(1)} LUFS</strong>
          </Show>
        </div>
        <Show when={norm() !== null}>
          <SelectRow
            clip={props.clip}
            path={`${a}.normalize`}
            label="Target"
            options={[
              { value: -23, label: '-23 LUFS (broadcast)' },
              { value: -16, label: '-16 LUFS' },
              { value: -14, label: '-14 LUFS (streaming)' },
              { value: -9, label: '-9 LUFS (loud)' },
            ]}
          />
          <div class="align-row">
            <button class="btn" disabled={busyLoud()} onClick={() => void measureNow()}>
              {busyLoud() ? 'Measuring…' : 'Measure LUFS'}
            </button>
          </div>
        </Show>
      </Section>
      <Section
        title="Noise reduction"
        enabled={getPath(props.clip, 'kind.audio.denoise') != null}
        onToggle={(on) => void setProp(props.clip, 'kind.audio.denoise', on ? 0.6 : null)}
      >
        <Show
          when={getPath(props.clip, 'kind.audio.denoise') != null}
          fallback={<div class="hint">Reduce hiss, hum, fan and room noise in voice recordings.</div>}
        >
          <NumRow clip={props.clip} path="kind.audio.denoise" label="Strength" min={0} max={1} k={100} unit="%" />
        </Show>
      </Section>
      <Section title="Beats">
        <PropertyRow label="Sensitivity">
          <Slider
            value={Math.round(sensitivity() * 100)}
            min={10}
            max={100}
            onInput={(v) => setSensitivity(v / 100)}
            aria-label="Beat sensitivity"
          />
          <span class="mono" style={{ width: '36px', 'text-align': 'right' }}>
            {Math.round(sensitivity() * 100)}%
          </span>
        </PropertyRow>
        <div class="align-row">
          <button class="btn" disabled={busyBeats()} onClick={() => void detectNow()}>
            {busyBeats() ? 'Detecting…' : 'Auto-detect'}
          </button>
          <button class="btn" onClick={() => void addBeat(props.clip)}>
            Add beat
          </button>
          <button class="btn" onClick={() => void setProp(props.clip, `${a}.beats`, [])}>
            Clear ({beats().length})
          </button>
        </div>
        <Show when={bpm() !== null}>
          <div class="hint mono">Estimated tempo: {Math.round(bpm() ?? 0)} BPM</div>
        </Show>
      </Section>
    </>
  );
}

async function addBeat(c: Clip): Promise<void> {
  if (c.kind.type !== 'media') return;
  const t = Math.round(Math.max(0, Math.min(c.duration, playhead() - c.start)));
  if (c.kind.audio.beats.includes(t)) return;
  await setProp(
    c,
    'kind.audio.beats',
    [...c.kind.audio.beats, t].sort((x, y) => x - y),
  );
}

export function VoicePanel(props: { clip: Clip }): JSX.Element {
  const fx = (): { preset: VoicePreset; amount: number; tone: number } | null =>
    getPath(props.clip, 'kind.audio.voiceFx') as { preset: VoicePreset; amount: number; tone: number } | null;
  const icons: Record<VoicePreset, IconName> = {
    chipmunk: 'Rabbit',
    deep: 'Mountain',
    robot: 'Bot',
    echo: 'Repeat',
    reverb: 'Church',
    megaphone: 'Megaphone',
    telephone: 'Phone',
    tremble: 'Activity',
    synth: 'Piano',
    alien: 'Orbit',
  };
  return (
    <div>
      <div class="shape-grid">
        <button
          class={`shape ${!fx() ? 'active' : ''}`}
          onClick={() => void setProp(props.clip, 'kind.audio.voiceFx', null)}
        >
          <Icon name="Ban" size={20} />
          <span>None</span>
        </button>
        <For each={catalog.voicePresets}>
          {(p) => (
            <button
              class={`shape ${fx()?.preset === p ? 'active' : ''}`}
              onClick={() => void setProp(props.clip, 'kind.audio.voiceFx', { preset: p, amount: 0.5, tone: 0.5 })}
            >
              <Icon name={icons[p]} size={20} />
              <span>{capitalize(p)}</span>
            </button>
          )}
        </For>
      </div>
      <Show when={fx()}>
        <NumRow clip={props.clip} path="kind.audio.voiceFx.amount" label="Amount" min={0} max={100} k={100} />
        <NumRow clip={props.clip} path="kind.audio.voiceFx.tone" label="Tone" min={0} max={100} k={100} />
      </Show>
    </div>
  );
}

function CurveEditor(props: {
  points: SpeedPoint[];
  onChange: (p: SpeedPoint[]) => void;
  onCommit: () => void;
}): JSX.Element {
  let svg!: SVGSVGElement;
  const W = 280;
  const H = 120;
  const toY = (rate: number): number => H / 2 - (Math.log10(rate) * H) / 2;
  const fromY = (y: number): number => Math.min(10, Math.max(0.1, 10 ** ((H / 2 - y) / (H / 2))));
  const drag = (i: number, e: PointerEvent): void => {
    e.preventDefault();
    svg.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent): void => {
      const r = svg.getBoundingClientRect();
      const x = Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width));
      const y = ev.clientY - r.top;
      const pts = props.points.map((p, j) =>
        j === i ? { x: i === 0 ? 0 : i === props.points.length - 1 ? 1 : x, y: fromY(y) } : p,
      );
      props.onChange(pts.sort((a, b) => a.x - b.x));
    };
    const up = (): void => {
      svg.removeEventListener('pointermove', move);
      svg.removeEventListener('pointerup', up);
      props.onCommit();
    };
    svg.addEventListener('pointermove', move);
    svg.addEventListener('pointerup', up);
  };
  const path = (): string => props.points.map((p, i) => `${i ? 'L' : 'M'} ${p.x * W} ${toY(p.y)}`).join(' ');
  return (
    <svg
      ref={svg}
      class="curve"
      viewBox={`0 0 ${W} ${H}`}
      onDblClick={(e) => {
        const r = svg.getBoundingClientRect();
        const x = (e.clientX - r.left) / r.width;
        props.onChange(
          [...props.points, { x, y: fromY(((e.clientY - r.top) / r.height) * H) }].sort((a, b) => a.x - b.x),
        );
        props.onCommit();
      }}
    >
      <line x1={0} x2={W} y1={H / 2} y2={H / 2} class="mid" />
      <path d={path()} class="line" />
      <For each={props.points}>
        {(p, i) => (
          <circle
            cx={p.x * W}
            cy={toY(p.y)}
            r={5}
            class="pt"
            onPointerDown={(e) => drag(i(), e)}
            onContextMenu={(e) => {
              e.preventDefault();
              if (i() > 0 && i() < props.points.length - 1) {
                props.onChange(props.points.filter((_, j) => j !== i()));
                props.onCommit();
              }
            }}
          />
        )}
      </For>
    </svg>
  );
}

export function SpeedPanel(props: { clip: Clip }): JSX.Element {
  const mode = (): string => ui.inspectorSub.speed ?? 'normal';
  const speed = (): Speed =>
    props.clip.kind.type === 'media' ? props.clip.kind.speed : { type: 'constant', rate: 1, preservePitch: true };
  const rate = (): number => {
    const sp = speed();
    return sp.type === 'constant' ? sp.rate : 1;
  };
  const setSpeed = (s: Speed): void => void A.run({ type: 'setSpeed', id: props.clip.id, speed: s }, true);
  const constant = (r: number): Speed => ({
    type: 'constant',
    rate: Math.round(r * 100) / 100,
    preservePitch: speed().preservePitch,
  });
  const drag = gesture(
    () => 'Speed',
    (r: number) => setSpeed(constant(r)),
  );
  /** Source span covered by the clip; a new duration recomputes the rate. */
  const sourceSpan = (): number => props.clip.duration * rate();
  const setDuration = (secs: number): void => {
    const d = secondsToFlicks(Math.max(0.05, secs));
    setSpeed(constant(Math.min(100, Math.max(0.1, sourceSpan() / d))));
  };
  const [draft, setDraft] = createSignal<SpeedPoint[] | null>(null);
  const pts = (): SpeedPoint[] => {
    const sp = speed();
    return draft() ?? (sp.type === 'curve' ? sp.points : (catalog.curvePresets[0]?.points ?? []));
  };
  const curvePreset = (): string | null => {
    const sp = speed();
    return sp.type === 'curve' ? sp.preset : 'none';
  };
  const presetLabel = (id: string): string =>
    ({ jumpCut: 'Jump cut', flashIn: 'Flash in', flashOut: 'Flash out' })[id] ?? capitalize(id);
  return (
    <div>
      <Tabs
        variant="segment"
        tabs={[
          { id: 'normal', label: 'Normal' },
          { id: 'curve', label: 'Curve' },
        ]}
        value={mode()}
        onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, speed: id })}
      />
      <Show
        when={mode() === 'curve'}
        fallback={
          <>
            <PropertyRow
              label="Speed"
              onReset={() => setSpeed({ type: 'constant', rate: 1, preservePitch: speed().preservePitch })}
            >
              <Slider
                value={rate()}
                min={0.1}
                max={100}
                log
                onInput={drag.send}
                onStart={drag.start}
                onEnd={drag.end}
                aria-label="Speed"
              />
              <NumberField
                value={rate()}
                min={0.1}
                max={100}
                step={0.1}
                decimals={1}
                unit="x"
                onInput={drag.send}
                onStart={drag.start}
                onEnd={drag.end}
              />
            </PropertyRow>
            <div class="speed-presets">
              <For each={[0.25, 0.5, 1, 1.5, 2, 4, 8]}>
                {(r) => (
                  <button class={`chip ${rate() === r ? 'on' : ''}`} onClick={() => setSpeed(constant(r))}>
                    {r}x
                  </button>
                )}
              </For>
            </div>
            <PropertyRow label="Duration" inline>
              <NumberField
                value={props.clip.duration / FLICKS_PER_SECOND}
                min={0.05}
                step={0.1}
                decimals={1}
                unit="s"
                width={110}
                onInput={setDuration}
              />
              <span class="mono muted">{formatTimecode(props.clip.duration, fps())}</span>
            </PropertyRow>
            <PropertyRow label="Change pitch" inline>
              <span style={{ flex: 1 }} />
              <Toggle
                value={!speed().preservePitch}
                onChange={(v) => setSpeed({ ...speed(), preservePitch: !v })}
                aria-label="Change pitch"
              />
            </PropertyRow>
          </>
        }
      >
        <div class="shape-grid">
          <For each={[{ id: 'none', points: [] as SpeedPoint[] }, ...catalog.curvePresets]}>
            {(p) => (
              <button
                class={`shape ${curvePreset() === p.id ? 'active' : ''}`}
                onClick={() =>
                  setSpeed(
                    p.id === 'none'
                      ? { type: 'constant', rate: 1, preservePitch: true }
                      : { type: 'curve', points: p.points, preset: p.id, preservePitch: true },
                  )
                }
              >
                <Icon name={p.id === 'none' ? 'Ban' : 'Spline'} size={18} />
                <span>{presetLabel(p.id)}</span>
              </button>
            )}
          </For>
        </div>
        <Show when={speed().type === 'curve'}>
          <div style={{ padding: '6px 14px' }}>
            <CurveEditor
              points={pts()}
              onChange={setDraft}
              onCommit={() => {
                const d = draft();
                if (d) setSpeed({ type: 'curve', points: d, preset: 'custom', preservePitch: speed().preservePitch });
                setDraft(null);
              }}
            />
            <div class="hint">
              Drag points (log scale 0.1×–10×). Double-click adds, right-click removes. Duration:{' '}
              {formatTimecode(props.clip.duration, fps())}
            </div>
          </div>
        </Show>
      </Show>
      <Section title="Smooth slow-mo" open={false}>
        <BoolRow clip={props.clip} path="kind.frameBlend" label="Frame blending" />
      </Section>
      <PropertyRow label="Reverse" inline>
        <span style={{ flex: 1 }} />
        <Toggle
          value={props.clip.kind.type === 'media' && props.clip.kind.reversed}
          onChange={() => void A.reverse()}
        />
      </PropertyRow>
    </div>
  );
}

function AnimCard(props: { id: string; name: string; active: boolean; onChoose: () => void }): JSX.Element {
  const [failed, setFailed] = createSignal(false);
  const src = (): string | null => (failed() ? null : api().fxThumbUrl('animation', props.id));
  return (
    <button class={`anim ${props.active ? 'active' : ''}`} title={props.name} onClick={() => props.onChoose()}>
      <span class="tile">
        <Show when={src()} fallback={<Icon name="Film" size={16} />}>
          {(u) => <img src={u()} alt="" loading="lazy" draggable={false} onError={() => setFailed(true)} />}
        </Show>
      </span>
      <span class="anim-name">{props.name}</span>
    </button>
  );
}

export function AnimationPanel(props: { clip: Clip; text?: boolean }): JSX.Element {
  const sub = (): AnimKind => (ui.inspectorSub.animation as AnimKind | undefined) ?? 'in';
  const anim = (): ClipAnimations =>
    (getPath(props.clip, 'kind.animation') as ClipAnimations | undefined) ?? {
      in: null,
      out: null,
      combo: null,
      loop: null,
    };
  const slot = (): keyof ClipAnimations =>
    sub() === 'in' ? 'in' : sub() === 'out' ? 'out' : sub() === 'loop' ? 'loop' : 'combo';
  const list = (): typeof catalog.animations =>
    catalog.animations.filter((a) => a.kind === sub() && (props.text ? true : !a.textOnly));
  const current = (): { presetId: string; duration: number } | null => anim()[slot()];
  const choose = (id: string | null): void => {
    const s = slot();
    const dur = current()?.duration ?? secondsToFlicks(s === 'combo' || s === 'loop' ? 1.5 : 0.5);
    const patch: Record<string, unknown> = { [s]: id ? { presetId: id, duration: dur } : null };
    if (s === 'combo' && id) Object.assign(patch, { in: null, out: null });
    if ((s === 'in' || s === 'out') && id) patch.combo = null;
    void setProp(props.clip, 'kind.animation', { ...anim(), ...patch });
  };
  const tabs = (): { id: string; label: string }[] => [
    { id: 'in', label: 'In' },
    { id: 'out', label: 'Out' },
    props.text ? { id: 'loop', label: 'Loop' } : { id: 'combo', label: 'Combo' },
  ];
  const dur = gesture(
    () => 'Animation duration',
    (v: number) => void setProp(props.clip, `kind.animation.${slot()}.duration`, secondsToFlicks(v)),
  );
  return (
    <div>
      <Tabs
        variant="segment"
        tabs={tabs()}
        value={sub()}
        onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, animation: id })}
      />
      <div class="anim-grid">
        <button class={`anim ${!current() ? 'active' : ''}`} onClick={() => choose(null)}>
          <span class="tile none">
            <Icon name="Ban" size={18} />
          </span>
          <span class="anim-name">None</span>
        </button>
        <For each={list()}>
          {(a) => (
            <AnimCard id={a.id} name={a.name} active={current()?.presetId === a.id} onChoose={() => choose(a.id)} />
          )}
        </For>
      </div>
      <Show when={current()}>
        {(c) => (
          <PropertyRow label="Duration">
            <Slider
              value={c().duration / FLICKS_PER_SECOND}
              min={0.1}
              max={Math.max(0.2, Math.min(10, props.clip.duration / FLICKS_PER_SECOND))}
              step={0.1}
              onInput={dur.send}
              onStart={dur.start}
              onEnd={dur.end}
              aria-label="Animation duration"
            />
            <NumberField
              value={c().duration / FLICKS_PER_SECOND}
              min={0.1}
              max={10}
              step={0.1}
              decimals={1}
              unit="s"
              onInput={dur.send}
              onStart={dur.start}
              onEnd={dur.end}
            />
          </PropertyRow>
        )}
      </Show>
    </div>
  );
}

const HSL_NAMES = ['Red', 'Orange', 'Yellow', 'Green', 'Cyan', 'Blue', 'Purple', 'Magenta'];
const HSL_COLORS = ['#ff3b30', '#ff9500', '#ffcc00', '#34c759', '#32d1e0', '#007aff', '#8e5cff', '#ff2d92'];

function CurvesEditor(props: { clip: Clip; base: string }): JSX.Element {
  const [ch, setCh] = createSignal<'luma' | 'r' | 'g' | 'b'>('luma');
  let svg!: SVGSVGElement;
  const S = 220;
  // Points being dragged are drawn locally; the backend gets throttled updates.
  const [live, setLive] = createSignal<{ x: number; y: number }[] | null>(null);
  const pts = (): { x: number; y: number }[] => {
    const raw =
      live() ?? (getPath(props.clip, `${props.base}.curves.${ch()}`) as { x: number; y: number }[] | undefined) ?? [];
    return raw.length
      ? raw
      : [
          { x: 0, y: 0 },
          { x: 1, y: 1 },
        ];
  };
  const save = (p: { x: number; y: number }[]): void => void setProp(props.clip, `${props.base}.curves.${ch()}`, p);
  const sendCurve = rafThrottle(save);
  const drag = (i: number, e: PointerEvent): void => {
    e.preventDefault();
    svg.setPointerCapture(e.pointerId);
    void A.beginTxn('Curves');
    const move = (ev: PointerEvent): void => {
      const r = svg.getBoundingClientRect();
      const x = Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width));
      const y = Math.min(1, Math.max(0, 1 - (ev.clientY - r.top) / r.height));
      const next = pts().map((p, j) => (j === i ? { x: i === 0 ? 0 : i === pts().length - 1 ? 1 : x, y } : p));
      setLive(next);
      sendCurve(next);
    };
    const up = (): void => {
      svg.removeEventListener('pointermove', move);
      svg.removeEventListener('pointerup', up);
      sendCurve.flush();
      setLive(null);
      void A.commitTxn();
    };
    svg.addEventListener('pointermove', move);
    svg.addEventListener('pointerup', up);
  };
  const color = (): string => ({ luma: '#e8e8e8', r: '#ff5a5a', g: '#4cd964', b: '#4aa3ff' })[ch()];
  return (
    <div style={{ padding: '6px 14px' }}>
      <Tabs
        variant="segment"
        tabs={[
          { id: 'luma', label: 'Luma' },
          { id: 'r', label: 'R' },
          { id: 'g', label: 'G' },
          { id: 'b', label: 'B' },
        ]}
        value={ch()}
        onChange={(v) => setCh(v as 'luma')}
      />
      <svg
        ref={svg}
        class="curves"
        viewBox={`0 0 ${S} ${S}`}
        onDblClick={(e) => {
          const r = svg.getBoundingClientRect();
          save(
            [...pts(), { x: (e.clientX - r.left) / r.width, y: 1 - (e.clientY - r.top) / r.height }].sort(
              (a, b) => a.x - b.x,
            ),
          );
        }}
      >
        <For each={[0.25, 0.5, 0.75]}>
          {(g) => (
            <>
              <line x1={g * S} x2={g * S} y1={0} y2={S} class="g" />
              <line y1={g * S} y2={g * S} x1={0} x2={S} class="g" />
            </>
          )}
        </For>
        <polyline
          points={[...pts()]
            .sort((a, b) => a.x - b.x)
            .map((p) => `${p.x * S},${(1 - p.y) * S}`)
            .join(' ')}
          fill="none"
          stroke={color()}
          stroke-width="1.6"
        />
        <For each={pts()}>
          {(p, i) => (
            <circle
              cx={p.x * S}
              cy={(1 - p.y) * S}
              r={5}
              fill={color()}
              onPointerDown={(e) => drag(i(), e)}
              onContextMenu={(e) => (
                e.preventDefault(),
                i() > 0 && i() < pts().length - 1 && save(pts().filter((_, j) => j !== i()))
              )}
            />
          )}
        </For>
      </svg>
      <button class="btn" onClick={() => save([])}>
        Reset curve
      </button>
    </div>
  );
}

function Wheel(props: { clip: Clip; base: string; name: 'lift' | 'gamma' | 'gain' | 'offset' }): JSX.Element {
  let el!: HTMLDivElement;
  const v = (): { x: number; y: number; luma: number } =>
    (getPath(props.clip, `${props.base}.wheels.${props.name}`) as
      { x: number; y: number; luma: number } | undefined) ?? { x: 0, y: 0, luma: 0 };
  const set = (nv: { x: number; y: number; luma: number }): void =>
    void setProp(props.clip, `${props.base}.wheels.${props.name}`, nv);
  // The puck follows the pointer locally; the backend gets throttled updates.
  const [live, setLive] = createSignal<{ x: number; y: number } | null>(null);
  const puck = (): { x: number; y: number } => live() ?? v();
  const sendWheel = rafThrottle(set);
  const luma = gesture(
    () => 'Color wheel',
    (l: number) => set({ ...v(), luma: l }),
  );
  const drag = (e: PointerEvent): void => {
    el.setPointerCapture(e.pointerId);
    void A.beginTxn('Color wheel');
    const move = (ev: PointerEvent): void => {
      const r = el.getBoundingClientRect();
      let x = ((ev.clientX - r.left) / r.width) * 2 - 1;
      let y = -(((ev.clientY - r.top) / r.height) * 2 - 1);
      const len = Math.hypot(x, y);
      if (len > 1) {
        x /= len;
        y /= len;
      }
      setLive({ x, y });
      sendWheel({ ...v(), x, y });
    };
    const up = (): void => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      sendWheel.flush();
      setLive(null);
      void A.commitTxn();
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    move(e);
  };
  return (
    <div class="wheel-cell">
      <div class="wheel" ref={el} onPointerDown={drag} onDblClick={() => set({ x: 0, y: 0, luma: v().luma })}>
        <span class="puck" style={{ left: `${50 + puck().x * 50}%`, top: `${50 - puck().y * 50}%` }} />
      </div>
      <span>{capitalize(props.name)}</span>
      <Slider
        value={v().luma}
        min={-1}
        max={1}
        step={0.01}
        onInput={luma.send}
        onStart={luma.start}
        onEnd={luma.end}
        aria-label={`${props.name} luminance`}
      />
    </div>
  );
}

export function AdjustPanel(props: { clip: Clip; base: string }): JSX.Element {
  const sub = (): string => ui.inspectorSub.adjust ?? 'basic';
  const [customLuts, setCustomLuts] = createSignal<CustomAsset[]>([]);
  onMount(() => {
    void api().listCustomLuts().then(setCustomLuts);
  });
  const lut = (): { filterId: string } | null =>
    getPath(props.clip, `${props.base}.lut`) as { filterId: string } | null;
  const lutOptions = () => [
    ...customLuts().map((f) => ({ value: f.id, label: `Imported · ${f.name}` })),
    ...catalog.filters.map((f) => ({ value: f.id, label: `${f.category} · ${f.name}` })),
  ];
  const importCube = async (): Promise<void> => {
    try {
      const added = await api().importLut();
      if (!added) return;
      setCustomLuts(await api().listCustomLuts());
      void setProp(props.clip, `${props.base}.lut`, { filterId: added.id, intensity: { base: 1 } });
      toast(`Imported LUT: ${added.name}`);
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <div>
      <Tabs
        variant="segment"
        tabs={[
          { id: 'basic', label: 'Basic' },
          { id: 'hsl', label: 'HSL' },
          { id: 'curves', label: 'Curves' },
          { id: 'wheels', label: 'Color wheel' },
        ]}
        value={sub()}
        onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, adjust: id })}
      />
      <Show when={sub() === 'basic'}>
        <Section
          title="LUT"
          enabled={!!lut()}
          onToggle={(v) =>
            void setProp(
              props.clip,
              `${props.base}.lut`,
              v ? { filterId: catalog.filters[0]?.id ?? '', intensity: { base: 1 } } : null,
            )
          }
        >
          <Show when={lut()}>
            <SelectRow clip={props.clip} path={`${props.base}.lut.filterId`} label="Name" options={lutOptions()} />
            <AnimRow
              clip={props.clip}
              path={`${props.base}.lut.intensity`}
              label="Intensity"
              min={0}
              max={100}
              k={100}
              def={100}
            />
          </Show>
          <div class="align-row">
            <button class="btn" onClick={() => void importCube()}>
              Import .cube LUT
            </button>
          </div>
        </Section>
        <Section title="Color">
          <AnimRow clip={props.clip} path={`${props.base}.temperature`} label="Temperature" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.tint`} label="Tint" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.saturation`} label="Saturation" min={-100} max={100} />
        </Section>
        <Section title="Lightness">
          <AnimRow clip={props.clip} path={`${props.base}.exposure`} label="Exposure" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.contrast`} label="Contrast" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.highlights`} label="Highlights" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.shadows`} label="Shadows" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.whites`} label="Whites" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.blacks`} label="Blacks" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.brilliance`} label="Brilliance" min={-100} max={100} />
        </Section>
        <Section title="Effects">
          <AnimRow clip={props.clip} path={`${props.base}.sharpen`} label="Sharpen" min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.clarity`} label="Clarity" min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.vignette`} label="Vignette" min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.fade`} label="Fade" min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.grain`} label="Grain" min={0} max={100} />
        </Section>
      </Show>
      <Show when={sub() === 'hsl'}>
        <HslPanel clip={props.clip} base={props.base} />
      </Show>
      <Show when={sub() === 'curves'}>
        <CurvesEditor clip={props.clip} base={props.base} />
      </Show>
      <Show when={sub() === 'wheels'}>
        <div class="wheels">
          <For each={['lift', 'gamma', 'gain', 'offset'] as const}>
            {(n) => <Wheel clip={props.clip} base={props.base} name={n} />}
          </For>
        </div>
      </Show>
    </div>
  );
}

function HslPanel(props: { clip: Clip; base: string }): JSX.Element {
  const [idx, setIdx] = createSignal(0);
  return (
    <div>
      <div class="swatches">
        <For each={HSL_COLORS}>
          {(c, i) => (
            <button
              class={`sw ${idx() === i() ? 'on' : ''}`}
              style={{ background: c }}
              title={HSL_NAMES[i()]}
              aria-label={HSL_NAMES[i()]}
              onClick={() => setIdx(i())}
            />
          )}
        </For>
      </div>
      <NumRow clip={props.clip} path={`${props.base}.hsl.${idx()}.hue`} label="Hue" min={-100} max={100} />
      <NumRow
        clip={props.clip}
        path={`${props.base}.hsl.${idx()}.saturation`}
        label="Saturation"
        min={-100}
        max={100}
      />
      <NumRow clip={props.clip} path={`${props.base}.hsl.${idx()}.lightness`} label="Lightness" min={-100} max={100} />
    </div>
  );
}

export function EffectParams(props: { clip: Clip; path: string }): JSX.Element {
  const inst = (): EffectInstance | undefined => getPath(props.clip, props.path) as EffectInstance | undefined;
  const def = (): (typeof catalog.effects)[number] | undefined =>
    catalog.effects.find((e) => e.id === inst()?.effectId);
  return (
    <Show when={def()}>
      {(d) => (
        <>
          <PropertyRow label="Name" inline>
            <span>{d().name}</span>
          </PropertyRow>
          <For each={d().params}>
            {(p) => (
              <AnimRow
                clip={props.clip}
                path={`${props.path}.params.${p.id}`}
                label={p.name}
                min={p.min}
                max={p.max}
                step={(p.max - p.min) / 200}
                decimals={2}
                def={p.default}
              />
            )}
          </For>
          <For each={d().colors}>
            {(c) => <ColorRow clip={props.clip} path={`${props.path}.colors.${c.id}`} label={c.name} />}
          </For>
        </>
      )}
    </Show>
  );
}

/** Returns a copy of `list` with the item at `from` moved to `to`. */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  const out = [...list];
  const [item] = out.splice(from, 1);
  if (item !== undefined) out.splice(Math.max(0, Math.min(out.length, to)), 0, item);
  return out;
}

export function EffectStack(props: { clip: Clip }): JSX.Element {
  const effects = (): EffectInstance[] => (getPath(props.clip, 'kind.effects') as EffectInstance[] | undefined) ?? [];
  const save = (list: EffectInstance[]): void => void setProp(props.clip, 'kind.effects', list);
  const [open, setOpen] = createSignal(0);
  return (
    <Show
      when={effects().length}
      fallback={<div class="hint">Drag an effect from the Effects panel onto this clip to add it.</div>}
    >
      <Index each={effects()}>
        {(e, i) => (
          <div class="fx-item">
            <div class="fx-head">
              <Checkbox
                value={e().enabled}
                onChange={(v) => save(effects().map((x, j) => (j === i ? { ...x, enabled: v } : x)))}
              />
              <button style={{ flex: 1, 'text-align': 'left' }} onClick={() => setOpen(i)}>
                {catalog.effects.find((d) => d.id === e().effectId)?.name ?? e().effectId}
              </button>
              <button
                class="icon-btn"
                aria-label="Move up"
                disabled={i === 0}
                onClick={() => save(moveItem(effects(), i, i - 1))}
              >
                <Icon name="ArrowUp" size={13} />
              </button>
              <button
                class="icon-btn"
                aria-label="Remove effect"
                onClick={() => save(effects().filter((_, j) => j !== i))}
              >
                <Icon name="Trash2" size={13} />
              </button>
            </div>
            <Show when={open() === i}>
              <EffectParams clip={props.clip} path={`kind.effects.${i}`} />
            </Show>
          </div>
        )}
      </Index>
    </Show>
  );
}

/**
 * Text content editor. While focused it owns its value (store updates that
 * round-trip during typing never overwrite what the user is typing or move the
 * caret), and the edit transaction is always committed: on blur, when the
 * selected clip changes, and when the editor is unmounted (WebKit fires no
 * blur for a focused element that is removed).
 */
function TextContentEditor(props: { clip: Clip; path: string }): JSX.Element {
  let el!: HTMLTextAreaElement;
  let editing: { id: string; path: string } | null = null;
  const stored = (): string => (getPath(props.clip, props.path) as string | undefined) ?? '';
  const send = rafThrottle((id: string, path: string, val: string) => {
    const c = project.clips[id];
    if (c) void setProp(c, path, val);
  });
  const finish = (): void => {
    if (!editing) return;
    send.flush();
    editing = null;
    void A.commitTxn();
  };
  createEffect(() => {
    const v = stored();
    if (!editing && el && el.value !== v) el.value = v;
  });
  createEffect(
    on(
      () => props.clip.id,
      () => {
        finish();
        if (el && document.activeElement !== el) el.value = stored();
      },
      { defer: true },
    ),
  );
  onCleanup(finish);
  return (
    <textarea
      ref={el}
      class="textedit"
      dir="auto"
      placeholder="Enter text"
      spellcheck={false}
      rows={3}
      onFocus={() => {
        editing = { id: props.clip.id, path: props.path };
        void A.beginTxn('Edit text');
      }}
      onBlur={finish}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Escape') e.currentTarget.blur();
      }}
      onInput={(e) => {
        if (!editing) {
          editing = { id: props.clip.id, path: props.path };
          void A.beginTxn('Edit text');
        }
        send(editing.id, editing.path, e.currentTarget.value);
      }}
    />
  );
}

export function TextPanel(props: { clip: Clip }): JSX.Element {
  const sub = (): string => ui.inspectorSub.text ?? 'basic';
  const st = 'kind.style';
  const isCaption = (): boolean => props.clip.kind.type === 'caption';
  const contentPath = (): string => (isCaption() ? 'kind.text' : 'kind.content');
  return (
    <div>
      <Tabs
        variant="segment"
        tabs={[
          { id: 'basic', label: 'Basic' },
          { id: 'bubble', label: 'Bubble' },
          { id: 'effects', label: 'Effects' },
        ]}
        value={sub()}
        onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, text: id })}
      />
      <Show when={sub() === 'basic'}>
        <div style={{ padding: '6px 14px' }}>
          <TextContentEditor clip={props.clip} path={contentPath()} />
        </div>
        <FontPicker clip={props.clip} path={`${st}.fontFamily`} />
        <NumRow clip={props.clip} path={`${st}.fontSize`} label="Font size" min={8} max={400} />
        <PropertyRow label="Pattern" inline>
          <div class="align-row" style={{ padding: 0 }}>
            <For
              each={
                [
                  ['bold', 'Bold'],
                  ['italic', 'Italic'],
                  ['underline', 'Underline'],
                ] as const
              }
            >
              {([k, icon]) => (
                <button
                  class={`icon-btn ${getPath(props.clip, `${st}.${k}`) ? 'active' : ''}`}
                  aria-label={k}
                  onClick={() => void setProp(props.clip, `${st}.${k}`, !getPath(props.clip, `${st}.${k}`))}
                >
                  <Icon name={icon} size={14} />
                </button>
              )}
            </For>
          </div>
        </PropertyRow>
        <SelectRow
          clip={props.clip}
          path={`${st}.case`}
          label="Case"
          options={[
            { value: 'default', label: 'Default' },
            { value: 'upper', label: 'UPPER' },
            { value: 'lower', label: 'lower' },
            { value: 'title', label: 'Title' },
          ]}
        />
        <ColorRow clip={props.clip} path={`${st}.color`} label="Color" />
        <NumRow clip={props.clip} path={`${st}.letterSpacing`} label="Character spacing" min={-20} max={100} />
        <NumRow
          clip={props.clip}
          path={`${st}.lineSpacing`}
          label="Line spacing"
          min={0.5}
          max={3}
          step={0.05}
          decimals={2}
        />
        <SelectRow
          clip={props.clip}
          path={`${st}.align`}
          label="Alignment"
          options={[
            { value: 'left', label: 'Left' },
            { value: 'center', label: 'Center' },
            { value: 'right', label: 'Right' },
          ]}
        />
        <Section
          title="Stroke"
          enabled={!!getPath(props.clip, `${st}.stroke.enabled`)}
          onToggle={(v) => void setProp(props.clip, `${st}.stroke.enabled`, v)}
        >
          <ColorRow clip={props.clip} path={`${st}.stroke.color`} label="Color" />
          <NumRow clip={props.clip} path={`${st}.stroke.width`} label="Width" min={0} max={40} />
        </Section>
        <Section
          title="Background"
          enabled={!!getPath(props.clip, `${st}.background.enabled`)}
          onToggle={(v) => void setProp(props.clip, `${st}.background.enabled`, v)}
        >
          <ColorRow clip={props.clip} path={`${st}.background.color`} label="Color" />
          <NumRow clip={props.clip} path={`${st}.background.opacity`} label="Opacity" min={0} max={100} k={100} />
          <NumRow clip={props.clip} path={`${st}.background.roundness`} label="Roundness" min={0} max={100} k={100} />
          <NumRow clip={props.clip} path={`${st}.background.paddingX`} label="Width" min={0} max={120} />
          <NumRow clip={props.clip} path={`${st}.background.paddingY`} label="Height" min={0} max={120} />
        </Section>
        <Section
          title="Shadow"
          enabled={!!getPath(props.clip, `${st}.shadow.enabled`)}
          onToggle={(v) => void setProp(props.clip, `${st}.shadow.enabled`, v)}
        >
          <ColorRow clip={props.clip} path={`${st}.shadow.color`} label="Color" />
          <NumRow clip={props.clip} path={`${st}.shadow.opacity`} label="Opacity" min={0} max={100} k={100} />
          <NumRow clip={props.clip} path={`${st}.shadow.blur`} label="Blur" min={0} max={60} />
          <NumRow clip={props.clip} path={`${st}.shadow.distance`} label="Distance" min={0} max={60} />
          <NumRow clip={props.clip} path={`${st}.shadow.angle`} label="Angle" min={-180} max={180} unit="°" />
        </Section>
        <Section
          title="Glow"
          enabled={!!getPath(props.clip, `${st}.glow.enabled`)}
          onToggle={(v) => void setProp(props.clip, `${st}.glow.enabled`, v)}
        >
          <ColorRow clip={props.clip} path={`${st}.glow.color`} label="Color" />
          <NumRow clip={props.clip} path={`${st}.glow.intensity`} label="Intensity" min={0} max={200} k={100} />
          <NumRow clip={props.clip} path={`${st}.glow.radius`} label="Radius" min={1} max={80} />
        </Section>
        <TransformPanel clip={props.clip} />
        <MotionBlurPanel clip={props.clip} />
      </Show>
      <Show when={sub() === 'bubble'}>
        <div class="shape-grid">
          <button
            class={`shape ${!getPath(props.clip, 'kind.bubble') ? 'active' : ''}`}
            onClick={() => void setProp(props.clip, 'kind.bubble', null)}
          >
            <Icon name="Ban" size={18} />
            <span>None</span>
          </button>
          <For each={catalog.bubbles}>
            {(b) => (
              <button
                class={`shape ${getPath(props.clip, 'kind.bubble') === b.id ? 'active' : ''}`}
                onClick={() => void setProp(props.clip, 'kind.bubble', b.id)}
              >
                <Icon name="MessageSquare" size={18} />
                <span>{b.name}</span>
              </button>
            )}
          </For>
        </div>
      </Show>
      <Show when={sub() === 'effects'}>
        <div class="grid-cards" style={{ padding: '10px 14px' }}>
          <For each={catalog.textPresets}>
            {(p) => (
              <div class="acard" onClick={() => void setProp(props.clip, st, p.style)}>
                <div class="thumb text-thumb" style={{ 'aspect-ratio': '1.6' }}>
                  <span
                    style={{
                      color: `rgb(${p.style.color.r * 255},${p.style.color.g * 255},${p.style.color.b * 255})`,
                      'font-weight': 800,
                      '-webkit-text-stroke': p.style.stroke.enabled ? '1px black' : undefined,
                    }}
                  >
                    Abc
                  </span>
                </div>
                <div class="name">{p.name}</div>
              </div>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
