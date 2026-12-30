import { For, Index, Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { Section, Select, Tabs, Toggle, Checkbox } from '../../components/Controls';
import { PropertyRow } from '../../components/PropertyRow';
import { Slider } from '../../components/Slider';
import { NumberField } from '../../components/NumberField';
import * as A from '../../core/actions';
import * as R from '../../core/arrange';
import { api } from '../../core/ipc';
import type { CustomAsset, MeterLevels } from '../../core/ipc/backend';
import type {
  AnimKind,
  AudioFx,
  BlendMode,
  Clip,
  ClipAnimations,
  ColorAdjust,
  Command,
  EffectInstance,
  FadeCurve,
  Speed,
  SpeedPoint,
  Stabilize,
  VoicePreset,
} from '../../core/ipc/model';
import { project } from '../../core/store/project';
import { jobRunning, jobStarted, jobs } from '../../core/store/jobs';
import { setUi, toast, ui } from '../../core/store/ui';
import { catalog } from '../../core/catalog';
import { getPath, propStepAll, setProp, setPropAll, targets } from '../../core/props';
import { sampleCurve } from '../../core/curve';
import { playhead } from '../../core/store/playback';
import { capitalize } from '../../core/util';
import { beginLive, liveOnly, liveValue } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { FLICKS_PER_SECOND, formatTimecode, secondsToFlicks } from '../../core/time';
import { fps } from '../../core/store/project';
import { startCrop } from '../../core/crop';
import { PAN_ZOOMS, panZoom, type PanZoom } from '../../core/panZoom';
import * as G from '../../core/grade';
import { pickPlace, toHsv } from '../../core/color';
import { emptyAdjust } from '../../core/clips';
import { patchAll, replacing } from '../../core/path';
import { FxChain } from './audioFx';
import { t } from '../../core/i18n';
import { AnimRow, BoolRow, ColorRow, NumRow, ScaleRow, SelectRow, Vec2Row, gesture } from './rows';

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
  const many = (): boolean => ui.selection.length > 1;
  // Several clips line up with each other, one clip with the picture.
  const align = (x: -1 | 0 | 1 | null, y: -1 | 0 | 1 | null): void =>
    void (many() ? R.alignTogether(x, y) : R.alignTo(x, y));
  const btn = (icon: IconName, label: string, f: () => void): JSX.Element => (
    <button class="icon-btn" title={label} aria-label={label} onClick={f}>
      <Icon name={icon} size={15} />
    </button>
  );
  return (
    <Section title={t('Transform')}>
      <ScaleRow
        clip={props.clip}
        path={`${vis}.scale`}
        uniform={(getPath(props.clip, `${vis}.uniformScale`) as boolean | undefined) ?? true}
      />
      <BoolRow clip={props.clip} path={`${vis}.uniformScale`} label={t('Uniform scale')} />
      <Vec2Row clip={props.clip} path={`${vis}.position`} label={t('Position')} kx={canvasW() / 2} ky={canvasH() / 2} />
      <AnimRow
        clip={props.clip}
        path={`${vis}.rotation`}
        label={t('Rotate')}
        min={-360}
        max={360}
        unit="°"
        step={0.1}
        decimals={1}
      />
      <Show when={((getPath(props.clip, `${vis}.position.keyframes`) as unknown[] | undefined) ?? []).length > 1}>
        <BoolRow clip={props.clip} path={`${vis}.orientToPath`} label={t('Turn with the path')} />
      </Show>
      <div class="align-row">
        {btn('AlignStartVertical', t('Align left'), () => align(-1, null))}
        {btn('AlignCenterVertical', t('Center horizontally'), () => align(0, null))}
        {btn('AlignEndVertical', t('Align right'), () => align(1, null))}
        {btn('AlignStartHorizontal', t('Align top'), () => align(null, -1))}
        {btn('AlignCenterHorizontal', t('Center vertically'), () => align(null, 0))}
        {btn('AlignEndHorizontal', t('Align bottom'), () => align(null, 1))}
        {btn('Minimize', t('Fit'), () => void R.fitCanvas('fit'))}
        {btn('Maximize', t('Fill'), () => void R.fitCanvas('fill'))}
      </div>
      <div class="align-row">
        {btn('FlipHorizontal2', t('Mirror'), () => void A.mirror())}
        {btn('FlipVertical2', t('Flip vertically'), () => void R.flipVertical())}
        {btn('RotateCw', t('Rotate 90°'), () => void A.rotate90())}
        {btn('Crop', t('Crop'), () => startCrop())}
        {btn('RotateCcw', t('Reset position, size and rotation'), () => void R.resetTransform())}
      </div>
      <Show when={many()}>
        <div class="align-row">
          {btn('AlignHorizontalSpaceBetween', t('Distribute horizontally'), () => void R.distribute('x'))}
          {btn('AlignVerticalSpaceBetween', t('Distribute vertically'), () => void R.distribute('y'))}
          {btn('MoveHorizontal', t('Same width as the first'), () => void R.matchSize('w'))}
          {btn('MoveVertical', t('Same height as the first'), () => void R.matchSize('h'))}
        </div>
      </Show>
    </Section>
  );
}

/** Slow movement over a picture, as in documentaries. */
export function PanZoomPanel(props: { clip: Clip }): JSX.Element {
  const amount = (): number => Number(ui.inspectorSub.panZoom ?? 20);
  const setAmount = (v: number): void => setUi('inspectorSub', { ...ui.inspectorSub, panZoom: String(v) });
  const apply = (move: PanZoom): void =>
    void panZoom(targets(props.clip, `${vis}.position`), move, amount() / 100, fitFraction);
  return (
    <Section title={t('Pan and zoom')} open={false}>
      <PropertyRow label={t('Amount')}>
        <Slider value={amount()} min={2} max={100} step={1} onInput={setAmount} aria-label={t('Pan and zoom amount')} />
        <NumberField
          value={amount()}
          min={2}
          max={100}
          unit="%"
          onInput={setAmount}
          aria-label={t('Pan and zoom amount')}
        />
      </PropertyRow>
      <div class="speed-presets">
        <For each={PAN_ZOOMS}>
          {(m) => (
            <button class="chip" onClick={() => apply(m.id)}>
              {m.label}
            </button>
          )}
        </For>
      </div>
      <div class="hint">{t('Sets position and scale keyframes from the start to the end of the clip.')}</div>
    </Section>
  );
}

export function BlendPanel(props: { clip: Clip }): JSX.Element {
  const modes = catalog.blendModes.map((m) => ({ value: m, label: t(capitalize(m.replace(/([A-Z])/g, ' $1'))) }));
  const active = (): boolean => {
    const mode = getPath(props.clip, `${vis}.blendMode`) as BlendMode | undefined;
    const op = getPath(props.clip, `${vis}.opacity`) as { base: number; keyframes?: unknown[] } | undefined;
    return (mode ?? 'normal') !== 'normal' || (op?.base ?? 1) < 1 || !!op?.keyframes?.length;
  };
  return (
    <Section
      title={t('Blend')}
      enabled={active()}
      onToggle={(on) =>
        !on && void setPropAll(props.clip, vis, { blendMode: 'normal', opacity: { base: 1, keyframes: [] } })
      }
    >
      <SelectRow clip={props.clip} path={`${vis}.blendMode`} label={t('Mode')} options={modes} />
      <AnimRow
        clip={props.clip}
        path={`${vis}.opacity`}
        label={t('Opacity')}
        min={0}
        max={100}
        unit="%"
        k={100}
        def={100}
      />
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
    <Section
      title={t('Motion blur')}
      enabled={value() > 0}
      onToggle={(on) => void setPropAll(props.clip, path, on ? 0.5 : 0)}
    >
      <NumRow clip={props.clip} path={path} label={t('Shutter angle')} min={0} max={720} unit="°" k={360} def={0.5} />
      <PropertyRow label={t('Presets')} inline>
        <div class="seg-mini">
          <For
            each={[
              { label: t('Subtle'), v: 0.25 },
              { label: t('Film 180°'), v: 0.5 },
              { label: t('Strong'), v: 1 },
              { label: t('Smear'), v: 2 },
            ]}
          >
            {(p) => (
              <button
                class="btn sm"
                classList={{ primary: Math.abs(value() - p.v) < 1e-3 }}
                onClick={() => void setPropAll(props.clip, path, p.v)}
              >
                {p.label}
              </button>
            )}
          </For>
        </div>
      </PropertyRow>
      <p class="hint muted">
        {t('Blurs the clip along its movement — keyframed position, scale, rotation and in/out animations.')}
      </p>
    </Section>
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
    <Section title={t('Stabilize')} enabled={!!st()} onToggle={toggle}>
      <Show when={st()} fallback={<div class="hint">{t('Remove camera shake from handheld footage.')}</div>}>
        <Show when={running()}>
          <div class="job-row">
            <div class="progress">
              <div style={{ width: `${pct()}%` }} />
            </div>
            <span class="muted mono">{pct()}%</span>
            <button class="btn ghost sm" onClick={() => api().cancelJob(jobId())}>
              {t('Cancel')}
            </button>
          </div>
          <div class="hint">{t('Analyzing camera motion. This runs once per video file.')}</div>
        </Show>
        <Show when={!analyzed() && !running()}>
          <div class="job-row">
            <span class="muted" style={{ flex: 1 }}>
              {t('Motion not analyzed')}
            </span>
            <button class="btn sm" onClick={analyze}>
              {t('Analyze')}
            </button>
          </div>
        </Show>
        <BoolRow clip={props.clip} path="kind.stabilize.tripod" label={t('Lock camera (tripod)')} />
        <Show when={!st()?.tripod}>
          <NumRow
            clip={props.clip}
            path="kind.stabilize.strength"
            label={t('Smoothness')}
            min={0}
            max={1}
            k={100}
            unit="%"
          />
        </Show>
        <BoolRow clip={props.clip} path="kind.stabilize.autoZoom" label={t('Auto crop edges')} />
      </Show>
    </Section>
  );
}

export function CutoutPanel(props: { clip: Clip }): JSX.Element {
  const ck = (): unknown => getPath(props.clip, 'kind.chromaKey');
  return (
    <Section
      title={t('Chroma key')}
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
        fallback={
          <div class="hint">{t('Remove a solid background color (green screen). Turn on to pick a key color.')}</div>
        }
      >
        <div style={{ display: 'flex', 'align-items': 'center', gap: '4px' }}>
          <div style={{ flex: 1 }}>
            <ColorRow clip={props.clip} path="kind.chromaKey.color" label={t('Key color')} />
          </div>
          <button
            class={`icon-btn ${ui.eyedropperActive ? 'active' : ''}`}
            style={{ 'margin-inline-end': '10px' }}
            title={t('Pick key color from Player')}
            aria-label={t('Pick key color from Player')}
            onClick={() => setUi('eyedropperActive', !ui.eyedropperActive)}
          >
            <Icon name="Pipette" size={15} />
          </button>
        </div>
        <NumRow clip={props.clip} path="kind.chromaKey.intensity" label={t('Intensity')} min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.shadow" label={t('Shadow')} min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.edgeFeather" label={t('Edge feather')} min={0} max={100} />
        <NumRow clip={props.clip} path="kind.chromaKey.spill" label={t('Spill removal')} min={0} max={100} />
        <BoolRow clip={props.clip} path="kind.chromaKey.viewMatte" label={t('View matte')} />
      </Show>
    </Section>
  );
}

const FADES: { value: FadeCurve; label: string }[] = [
  { value: 'linear', label: t('Straight') },
  { value: 'equalPower', label: t('Even loudness') },
  { value: 'exponential', label: t('Slow start') },
  { value: 'sCurve', label: t('Soft at both ends') },
];

export function AudioPanel(props: { clip: Clip }): JSX.Element {
  const a = 'kind.audio';
  const norm = (): number | null => getPath(props.clip, `${a}.normalize`) as number | null;
  const measured = (): number | null => getPath(props.clip, `${a}.measuredLufs`) as number | null;
  const beats = (): number[] => (getPath(props.clip, `${a}.beats`) as number[] | undefined) ?? [];
  const media = (): boolean => props.clip.kind.type === 'media';
  const streams = (): { value: number; label: string }[] =>
    (props.clip.kind.type === 'media' ? (project.media[props.clip.kind.media]?.info.audioStreams ?? []) : []).map(
      (s, i) => ({
        value: i,
        label: [`${i + 1}`, s.title, s.language, t('{n} ch', { n: s.channels })].filter(Boolean).join(' · '),
      }),
    );
  const fx = (): AudioFx[] => liveValue<AudioFx[]>(props.clip, `${a}.fx`) ?? [];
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
      toast(t('Measured {lufs} LUFS', { lufs: lufs.toFixed(1) }));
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
      toast(t('Detected {n} beats{tempo}', { n: r.onsets.length, tempo: r.bpm ? ` (${Math.round(r.bpm)} BPM)` : '' }));
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusyBeats(false);
    }
  };
  const pct = (v: number): string => `${Math.min(100, Math.max(0, Math.round(v * 100)))}%`;
  return (
    <>
      <Section title={t('Basic')}>
        <AnimRow
          clip={props.clip}
          path={`${a}.volumeDb`}
          label={t('Volume')}
          min={-60}
          max={20}
          unit="dB"
          step={0.1}
          decimals={1}
        />
        <NumRow
          clip={props.clip}
          path={`${a}.fadeIn`}
          label={t('Fade in')}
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
          label={t('Fade out')}
          min={0}
          max={10}
          step={0.1}
          unit="s"
          k={1 / FLICKS_PER_SECOND}
          decimals={1}
        />
        <Show when={((getPath(props.clip, `${a}.fadeIn`) as number | undefined) ?? 0) > 0}>
          <SelectRow clip={props.clip} path={`${a}.fadeInCurve`} label={t('Fade in shape')} options={FADES} />
        </Show>
        <Show when={((getPath(props.clip, `${a}.fadeOut`) as number | undefined) ?? 0) > 0}>
          <SelectRow clip={props.clip} path={`${a}.fadeOutCurve`} label={t('Fade out shape')} options={FADES} />
        </Show>
        <AnimRow clip={props.clip} path={`${a}.pan`} label={t('Pan')} min={-100} max={100} k={100} />
        <SelectRow
          clip={props.clip}
          path={`${a}.channels`}
          label={t('Channels')}
          options={[
            { value: 'stereo', label: t('Stereo') },
            { value: 'left', label: t('Left on both sides') },
            { value: 'right', label: t('Right on both sides') },
            { value: 'mono', label: t('Mix to mono') },
            { value: 'swap', label: t('Swap left and right') },
          ]}
        />
        <Show when={streams().length > 1}>
          <SelectRow clip={props.clip} path="kind.audioStream" label={t('Sound track')} options={streams()} />
        </Show>
        <div class="meter-box" aria-label={t('Master audio meters')}>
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
      <Section title={t('Effects')} open={fx().length > 0}>
        <FxChain
          fx={fx()}
          step={(list) => propStepAll(props.clip, `${a}.fx`, list)}
          save={(list) => void setPropAll(props.clip, `${a}.fx`, list)}
        />
      </Section>
      <Show when={media()}>
        <Section
          title={t('Normalize loudness')}
          enabled={norm() !== null}
          onToggle={(v) => {
            void setPropAll(props.clip, `${a}.normalize`, v ? -14 : null);
            if (v && measured() === null) void measureNow();
          }}
        >
          <div class="hint">
            {t('Normalize the loudness of the selected clip to a target level (EBU R128).')}
            <Show when={measured() !== null}>
              {' '}
              {t('Measured:')} <strong class="mono">{measured()?.toFixed(1)} LUFS</strong>
            </Show>
          </div>
          <Show when={norm() !== null}>
            <SelectRow
              clip={props.clip}
              path={`${a}.normalize`}
              label={t('Target')}
              options={[
                { value: -23, label: '-23 LUFS (broadcast)' },
                { value: -16, label: '-16 LUFS' },
                { value: -14, label: '-14 LUFS (streaming)' },
                { value: -9, label: '-9 LUFS (loud)' },
              ]}
            />
            <div class="align-row">
              <button class="btn" disabled={busyLoud()} onClick={() => void measureNow()}>
                {busyLoud() ? t('Measuring…') : t('Measure LUFS')}
              </button>
            </div>
          </Show>
        </Section>
        <Section
          title={t('Noise reduction')}
          enabled={getPath(props.clip, 'kind.audio.denoise') != null}
          onToggle={(on) => void setPropAll(props.clip, 'kind.audio.denoise', on ? 0.6 : null)}
        >
          <Show
            when={getPath(props.clip, 'kind.audio.denoise') != null}
            fallback={<div class="hint">{t('Reduce hiss, hum, fan and room noise in voice recordings.')}</div>}
          >
            <NumRow
              clip={props.clip}
              path="kind.audio.denoise"
              label={t('Strength')}
              min={0}
              max={1}
              k={100}
              unit="%"
            />
          </Show>
        </Section>
        <Section title={t('Beats')}>
          <PropertyRow label={t('Sensitivity')}>
            <Slider
              value={Math.round(sensitivity() * 100)}
              min={10}
              max={100}
              onInput={(v) => setSensitivity(v / 100)}
              aria-label={t('Beat sensitivity')}
            />
            <span class="mono" style={{ width: '36px', 'text-align': 'right' }}>
              {Math.round(sensitivity() * 100)}%
            </span>
          </PropertyRow>
          <div class="align-row">
            <button class="btn" disabled={busyBeats()} onClick={() => void detectNow()}>
              {busyBeats() ? t('Detecting…') : t('Auto-detect')}
            </button>
            <button class="btn" onClick={() => void addBeat(props.clip)}>
              {t('Add beat')}
            </button>
            <button class="btn" onClick={() => void setProp(props.clip, `${a}.beats`, [])}>
              {t('Clear ({n})', { n: beats().length })}
            </button>
          </div>
          <Show when={beats().length}>
            <div class="align-row">
              <span class="hint">{t('Cut the picture at')}</span>
              <For each={[1, 2, 4]}>
                {(n) => (
                  <button class="btn" onClick={() => void A.cutToBeats(n)}>
                    {n === 1 ? t('every beat') : t('every {n}', { n })}
                  </button>
                )}
              </For>
            </div>
          </Show>
          <Show when={bpm() !== null}>
            <div class="hint mono">{t('Estimated tempo: {bpm} BPM', { bpm: Math.round(bpm() ?? 0) })}</div>
          </Show>
        </Section>
      </Show>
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
          onClick={() => void setPropAll(props.clip, 'kind.audio.voiceFx', null)}
        >
          <Icon name="Ban" size={20} />
          <span>{t('None')}</span>
        </button>
        <For each={catalog.voicePresets}>
          {(p) => (
            <button
              class={`shape ${fx()?.preset === p ? 'active' : ''}`}
              onClick={() => void setPropAll(props.clip, 'kind.audio.voiceFx', { preset: p, amount: 0.5, tone: 0.5 })}
            >
              <Icon name={icons[p]} size={20} />
              <span>{t(capitalize(p))}</span>
            </button>
          )}
        </For>
      </div>
      <Show when={fx()}>
        <NumRow clip={props.clip} path="kind.audio.voiceFx.amount" label={t('Amount')} min={0} max={100} k={100} />
        <NumRow clip={props.clip} path="kind.audio.voiceFx.tone" label={t('Tone')} min={0} max={100} k={100} />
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
  const mode = (): string => (props.clip.kind.type === 'media' ? (ui.inspectorSub.speed ?? 'normal') : 'normal');
  const speed = (): Speed =>
    props.clip.kind.type === 'media'
      ? props.clip.kind.speed
      : { type: 'constant', rate: props.clip.kind.type === 'compound' ? props.clip.kind.rate : 1, preservePitch: true };
  const media = (): boolean => props.clip.kind.type === 'media';
  const rate = (): number => {
    const shown = liveOnly<number>(props.clip.id, 'speed.rate');
    if (shown !== undefined) return shown;
    const sp = speed();
    return sp.type === 'constant' ? sp.rate : 1;
  };
  const setSpeed = (s: Speed): void => void A.run({ type: 'setSpeed', id: props.clip.id, speed: s }, true);
  const constant = (r: number): Extract<Speed, { type: 'constant' }> => ({
    type: 'constant',
    rate: Math.round(r * 100) / 100,
    preservePitch: speed().preservePitch,
  });
  const drag = gesture(
    () => t('Speed'),
    (_at, r: number) => ({
      commands: [{ type: 'setSpeed', id: props.clip.id, speed: constant(r) }],
      overrides: { [props.clip.id]: { 'speed.rate': constant(r).rate } },
    }),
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
    ({ jumpCut: t('Jump cut'), flashIn: t('Flash in'), flashOut: t('Flash out') })[id] ?? t(capitalize(id));
  return (
    <div>
      <Show when={media()}>
        <Tabs
          variant="segment"
          tabs={[
            { id: 'normal', label: t('Normal') },
            { id: 'curve', label: t('Curve') },
          ]}
          value={mode()}
          onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, speed: id })}
        />
      </Show>
      <Show
        when={mode() === 'curve'}
        fallback={
          <>
            <PropertyRow
              label={t('Speed')}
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
                aria-label={t('Speed')}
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
                aria-label={t('Speed')}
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
            <PropertyRow label={t('Duration')} inline>
              <NumberField
                value={props.clip.duration / FLICKS_PER_SECOND}
                min={0.05}
                step={0.1}
                decimals={1}
                unit="s"
                width={110}
                onInput={setDuration}
                aria-label={t('Duration')}
              />
              <span class="mono muted">{formatTimecode(props.clip.duration, fps())}</span>
            </PropertyRow>
            <Show when={media()}>
              <PropertyRow label={t('Change pitch')} inline>
                <span style={{ flex: 1 }} />
                <Toggle
                  value={!speed().preservePitch}
                  onChange={(v) => setSpeed({ ...speed(), preservePitch: !v })}
                  aria-label={t('Change pitch')}
                />
              </PropertyRow>
            </Show>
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
                      : { type: 'curve', points: p.points, preset: p.id, preservePitch: true, window: [0, 1] },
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
                const s = speed();
                if (d)
                  setSpeed({
                    type: 'curve',
                    points: d,
                    preset: 'custom',
                    preservePitch: s.preservePitch,
                    window: s.type === 'curve' ? s.window : [0, 1],
                  });
                setDraft(null);
              }}
            />
            <div class="hint">
              {t('Drag points (log scale 0.1×–10×). Double-click adds, right-click removes. Duration: {time}', {
                time: formatTimecode(props.clip.duration, fps()),
              })}
            </div>
          </div>
        </Show>
      </Show>
      <Show when={media()}>
        <SmoothSection clip={props.clip} />
        <PropertyRow label={t('Reverse')} inline>
          <span style={{ flex: 1 }} />
          <Toggle
            value={props.clip.kind.type === 'media' && props.clip.kind.reversed}
            onChange={() => void A.reverse()}
          />
        </PropertyRow>
      </Show>
    </div>
  );
}

/** How a slowed clip fills the time between its frames. */
function SmoothSection(props: { clip: Clip }): JSX.Element {
  const value = (): string =>
    getPath(props.clip, 'kind.smooth') ? 'smooth' : getPath(props.clip, 'kind.frameBlend') ? 'blend' : 'repeat';
  const job = (): string => `smooth-${props.clip.id}`;
  const choose = async (v: string): Promise<void> => {
    const list = targets(props.clip, 'kind.frameBlend');
    const commands = list.map((c): Command => ({
      type: 'setClipProps',
      id: c.id,
      patch: { kind: { smooth: v === 'smooth', frameBlend: v === 'blend' } },
    }));
    if (!(await A.run({ type: 'batch', label: t('Slow motion'), commands }, true)) || v !== 'smooth') return;
    try {
      for (const c of list) await api().makeSmooth(c.id);
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <Section title={t('Slow motion')}>
      <PropertyRow label={t('Between frames')} inline>
        <Select
          value={value()}
          options={[
            { value: 'repeat', label: t('Repeat frames') },
            { value: 'blend', label: t('Blend frames') },
            { value: 'smooth', label: t('Compute new frames') },
          ]}
          aria-label={t('Between frames')}
          onChange={(v) => void choose(v)}
        />
      </PropertyRow>
      <Show when={value() === 'smooth'}>
        <Show
          when={jobRunning(job())}
          fallback={
            <div class="hint">
              {t('New pictures are computed for clips slower than the project. This can take a while.')}
            </div>
          }
        >
          <div class="job-row">
            <div class="progress">
              <div style={{ width: `${Math.round((jobs[job()]?.progress ?? 0) * 100)}%` }} />
            </div>
            <button class="btn ghost sm" onClick={() => api().cancelJob(job())}>
              {t('Cancel')}
            </button>
          </div>
          <div class="hint">{t('Until this is done, frames are blended.')}</div>
        </Show>
      </Show>
    </Section>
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
    void setPropAll(props.clip, 'kind.animation', { ...anim(), ...patch });
  };
  const tabs = (): { id: string; label: string }[] => [
    { id: 'in', label: t('In') },
    { id: 'out', label: t('Out') },
    props.text ? { id: 'loop', label: t('Loop') } : { id: 'combo', label: t('Combo') },
  ];
  const shownDur = (): number => liveValue<number>(props.clip, `kind.animation.${slot()}.duration`) ?? 0;
  const dur = gesture(
    () => t('Animation duration'),
    (_at, v: number) => propStepAll(props.clip, `kind.animation.${slot()}.duration`, secondsToFlicks(v)),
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
          <span class="anim-name">{t('None')}</span>
        </button>
        <For each={list()}>
          {(a) => (
            <AnimCard id={a.id} name={a.name} active={current()?.presetId === a.id} onChoose={() => choose(a.id)} />
          )}
        </For>
      </div>
      <Show when={current()}>
        <PropertyRow label={t('Duration')}>
          <Slider
            value={shownDur() / FLICKS_PER_SECOND}
            min={0.1}
            max={Math.max(0.2, Math.min(10, props.clip.duration / FLICKS_PER_SECOND))}
            step={0.1}
            onInput={dur.send}
            onStart={dur.start}
            onEnd={dur.end}
            aria-label={t('Animation duration')}
          />
          <NumberField
            aria-label={t('Animation duration')}
            value={shownDur() / FLICKS_PER_SECOND}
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
      </Show>
    </div>
  );
}

const HSL_NAMES = [t('Red'), t('Orange'), t('Yellow'), t('Green'), t('Cyan'), t('Blue'), t('Purple'), t('Magenta')];
const HSL_COLORS = ['#ff3b30', '#ff9500', '#ffcc00', '#34c759', '#32d1e0', '#007aff', '#8e5cff', '#ff2d92'];

type Channel = 'luma' | 'r' | 'g' | 'b' | 'hueHue' | 'hueSat' | 'hueLuma';
const CHANNELS: { id: Channel; label: string }[] = [
  { id: 'luma', label: t('Luma') },
  { id: 'r', label: 'R' },
  { id: 'g', label: 'G' },
  { id: 'b', label: 'B' },
  { id: 'hueHue', label: t('Hue') },
  { id: 'hueSat', label: t('Sat') },
  { id: 'hueLuma', label: t('Light') },
];
const DIAGONAL = [
  { x: 0, y: 0 },
  { x: 1, y: 1 },
];
/** One point per main colour, nothing changed. */
const LEVEL = [0, 1, 2, 3, 4, 5].map((i) => ({ x: i / 6, y: 0.5 }));

function CurvesEditor(props: { clip: Clip; base: string }): JSX.Element {
  const [ch, setCh] = createSignal<Channel>('luma');
  let svg!: SVGSVGElement;
  const S = 220;
  const hue = (): boolean => ch().startsWith('hue');
  const path = (): string => `${props.base}.curves.${ch()}`;
  const pts = (): { x: number; y: number }[] => {
    const raw = liveValue<{ x: number; y: number }[]>(props.clip, path()) ?? [];
    return raw.length ? raw : hue() ? LEVEL : DIAGONAL;
  };
  const save = (p: { x: number; y: number }[]): void => void setPropAll(props.clip, path(), p);
  const drag = (i: number, e: PointerEvent): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    const from = pts().map((p) => ({ x: p.x, y: p.y }));
    const edit = beginLive(t('Curves'));
    dragPointer(svg, e, {
      move: (ev) => {
        const r = svg.getBoundingClientRect();
        const x = Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width));
        const y = Math.min(1, Math.max(0, 1 - (ev.clientY - r.top) / r.height));
        const next = from.map((p, j) =>
          j === i ? { x: hue() ? x : i === 0 ? 0 : i === from.length - 1 ? 1 : x, y } : p,
        );
        const s = propStepAll(props.clip, path(), next);
        edit.update(s.commands, { overrides: s.overrides ?? {} });
      },
      up: () => void edit.commit(),
      cancel: () => edit.cancel(),
    });
  };
  /** Adds a point where the clicked colour lies on this curve. */
  const pick = async (): Promise<void> => {
    const p = await pickPlace();
    if (!p) return;
    const own =
      props.clip.kind.type === 'media'
        ? await api()
            .sampleSourceColor(props.clip.id, playhead(), p.at.x, p.at.y)
            .catch(() => null)
        : null;
    const c = own ? { r: own[0], g: own[1], b: own[2], a: 1 } : p.color;
    const id = ch();
    const x = hue() ? toHsv(c).h / 360 : id === 'luma' ? 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b : c[id as 'r'];
    const y = sampleCurve(pts(), 200, hue())[Math.round(x * 200)] ?? x;
    if (!pts().some((o) => Math.abs(o.x - x) < 0.02)) save([...pts(), { x, y }].sort((a, b) => a.x - b.x));
  };
  const color = (): string =>
    (({ r: '#ff5a5a', g: '#4cd964', b: '#4aa3ff' }) as Partial<Record<Channel, string>>)[ch()] ?? 'var(--text)';
  const line = (): string =>
    sampleCurve(pts(), 110, hue())
      .map((y, i) => `${((i / 110) * S).toFixed(1)},${((1 - y) * S).toFixed(1)}`)
      .join(' ');
  return (
    <div style={{ padding: '6px 14px' }}>
      <Tabs variant="segment" tabs={CHANNELS} value={ch()} onChange={(v) => setCh(v as Channel)} />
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
        <Show when={hue()}>
          <defs>
            <linearGradient id="hue-back">
              <For each={['#f00', '#ff0', '#0f0', '#0ff', '#00f', '#f0f', '#f00']}>
                {(c, i) => <stop offset={i() / 6} stop-color={c} />}
              </For>
            </linearGradient>
          </defs>
          <rect width={S} height={S} fill="url(#hue-back)" opacity={0.28} />
        </Show>
        <For each={[0.25, 0.5, 0.75]}>
          {(g) => (
            <>
              <line x1={g * S} x2={g * S} y1={0} y2={S} class="g" />
              <line y1={g * S} y2={g * S} x1={0} x2={S} class="g" />
            </>
          )}
        </For>
        <polyline points={line()} fill="none" stroke={color()} stroke-width="1.6" />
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
                (hue() ? pts().length > 1 : i() > 0 && i() < pts().length - 1) &&
                  save(pts().filter((_, j) => j !== i()))
              )}
            />
          )}
        </For>
      </svg>
      <Show when={hue()}>
        <div class="hint">
          {
            {
              hueHue: t('Shift single colors toward their neighbors.'),
              hueSat: t('Make single colors stronger or weaker.'),
              hueLuma: t('Make single colors lighter or darker.'),
            }[ch() as 'hueHue']
          }
        </div>
      </Show>
      <div class="align-row">
        <button class="btn" onClick={() => void pick()}>
          <Icon name="Pipette" size={13} /> {t('Pick point')}
        </button>
        <button class="btn" onClick={() => save([])}>
          {t('Reset curve')}
        </button>
      </div>
    </div>
  );
}

function Wheel(props: { clip: Clip; base: string; name: 'lift' | 'gamma' | 'gain' | 'offset' }): JSX.Element {
  let el!: HTMLDivElement;
  const path = (): string => `${props.base}.wheels.${props.name}`;
  const v = (): { x: number; y: number; luma: number } =>
    liveValue<{ x: number; y: number; luma: number }>(props.clip, path()) ?? { x: 0, y: 0, luma: 0 };
  const set = (nv: { x: number; y: number; luma: number }): void => void setPropAll(props.clip, path(), nv);
  const luma = gesture(
    () => t('Color wheel'),
    (_at, l: number) => propStepAll(props.clip, path(), { ...v(), luma: l }),
  );
  const drag = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    const edit = beginLive(t('Color wheel'));
    const base = { ...v() };
    const move = (ev: PointerEvent): void => {
      const r = el.getBoundingClientRect();
      let x = ((ev.clientX - r.left) / r.width) * 2 - 1;
      let y = -(((ev.clientY - r.top) / r.height) * 2 - 1);
      const len = Math.hypot(x, y);
      if (len > 1) {
        x /= len;
        y /= len;
      }
      const s = propStepAll(props.clip, path(), { ...base, x, y });
      edit.update(s.commands, { overrides: s.overrides ?? {} });
    };
    dragPointer(el, e, { move, up: () => void edit.commit(), cancel: () => edit.cancel() });
    move(e);
  };
  return (
    <div class="wheel-cell">
      <div class="wheel" ref={el} onPointerDown={drag} onDblClick={() => set({ x: 0, y: 0, luma: v().luma })}>
        <span class="puck" style={{ left: `${50 + v().x * 50}%`, top: `${50 - v().y * 50}%` }} />
      </div>
      <span>{t(capitalize(props.name))}</span>
      <Slider
        value={v().luma}
        min={-1}
        max={1}
        step={0.01}
        onInput={luma.send}
        onStart={luma.start}
        onEnd={luma.end}
        aria-label={t('{name} luminance', { name: t(capitalize(props.name)) })}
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
    ...customLuts().map((f) => ({ value: f.id, label: t('Imported · {name}', { name: f.name }) })),
    ...catalog.filters.map((f) => ({ value: f.id, label: `${f.category} · ${f.name}` })),
  ];
  const importCube = async (): Promise<void> => {
    try {
      const added = await api().importLut();
      if (!added) return;
      setCustomLuts(await api().listCustomLuts());
      void setPropAll(props.clip, `${props.base}.lut`, { filterId: added.id, intensity: { base: 1 } });
      toast(t('Imported LUT: {name}', { name: added.name }));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  /** Puts some of the settings back. */
  const reset = (...keys: (keyof ColorAdjust)[]): void => {
    const zero = emptyAdjust();
    const commands = targets(props.clip, props.base).map((c): Command => {
      const now = getPath(c, props.base) as ColorAdjust;
      const patch = patchAll(
        Object.fromEntries(keys.map((k) => [`${props.base}.${k}`, replacing(now[k], zero[k] ?? null)])),
      );
      return { type: 'setClipProps', id: c.id, patch };
    });
    void A.run({ type: 'batch', label: t('Reset color'), commands }, true);
  };
  const Reset = (p: { name: string; keys: (keyof ColorAdjust)[] }): JSX.Element => (
    <button
      class="icon-btn"
      title={t('Reset {name}', { name: p.name })}
      aria-label={t('Reset {name}', { name: p.name })}
      onClick={() => reset(...p.keys)}
    >
      <Icon name="RotateCcw" size={13} />
    </button>
  );
  const tool = (icon: IconName, label: string, f: () => void, on = false): JSX.Element => (
    <button class={`icon-btn ${on ? 'active' : ''}`} title={label} aria-label={label} aria-pressed={on} onClick={f}>
      <Icon name={icon} size={15} />
    </button>
  );
  const COLOR: (keyof ColorAdjust)[] = ['temperature', 'tint', 'saturation'];
  const LIGHT: (keyof ColorAdjust)[] = [
    'exposure',
    'contrast',
    'highlights',
    'shadows',
    'whites',
    'blacks',
    'brilliance',
  ];
  const DETAIL: (keyof ColorAdjust)[] = ['sharpen', 'clarity', 'vignette', 'fade', 'grain'];
  return (
    <div>
      <div class="grade-bar">
        <div class="seg-mini" role="group" aria-label={t('Color version')}>
          <For each={G.VERSIONS}>
            {(name, i) => (
              <button
                class="btn sm"
                classList={{ primary: G.activeVersion(props.clip) === i(), faint: !G.hasVersion(props.clip, i()) }}
                title={
                  G.hasVersion(props.clip, i())
                    ? t('Color version {name}', { name })
                    : t('Start version {name} from this color', { name })
                }
                aria-pressed={G.activeVersion(props.clip) === i()}
                onClick={() => void G.useVersion(props.clip, i())}
              >
                {name}
              </button>
            )}
          </For>
        </div>
        <span style={{ flex: 1 }} />
        {tool(
          'Columns2',
          t('Compare before and after'),
          () => setUi('compare', ui.compare === null ? 0.5 : null),
          ui.compare !== null,
        )}
        <Show when={props.clip.kind.type === 'media'}>
          {tool(
            'Pipette',
            t('White balance: pick something grey or white'),
            () => void G.pickWhite(props.clip, props.base),
          )}
        </Show>
        {tool('Copy', t('Copy color'), G.copyGrade)}
        {tool('ClipboardPaste', t('Paste color'), () => void G.pasteGrade())}
        {tool('RotateCcw', t('Reset all color settings'), () =>
          reset(...(Object.keys(emptyAdjust()) as (keyof ColorAdjust)[])),
        )}
      </div>
      <Show when={props.clip.kind.type === 'media'}>
        <div class="align-row">
          <button class="btn sm" onClick={() => G.setReference(playhead())}>
            {t('Use frame as reference')}
          </button>
          <button
            class="btn sm"
            disabled={G.reference() === null}
            title={t('Changes light and color so that this clip looks like the reference frame')}
            onClick={() => void G.matchToReference(props.clip, props.base)}
          >
            {t('Match to')} {G.reference() === null ? 'reference' : formatTimecode(G.reference() ?? 0, fps())}
          </button>
        </div>
      </Show>
      <Tabs
        variant="segment"
        tabs={[
          { id: 'basic', label: t('Basic') },
          { id: 'hsl', label: 'HSL' },
          { id: 'curves', label: t('Curves') },
          { id: 'wheels', label: t('Color wheel') },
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
            <SelectRow clip={props.clip} path={`${props.base}.lut.filterId`} label={t('Name')} options={lutOptions()} />
            <AnimRow
              clip={props.clip}
              path={`${props.base}.lut.intensity`}
              label={t('Intensity')}
              min={0}
              max={100}
              k={100}
              def={100}
            />
          </Show>
          <div class="align-row">
            <button class="btn" onClick={() => void importCube()}>
              {t('Import .cube LUT')}
            </button>
          </div>
        </Section>
        <Section title={t('Color')} tools={<Reset name="color" keys={COLOR} />}>
          <AnimRow clip={props.clip} path={`${props.base}.temperature`} label={t('Temperature')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.tint`} label={t('Tint')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.saturation`} label={t('Saturation')} min={-100} max={100} />
        </Section>
        <Section title={t('Lightness')} tools={<Reset name="lightness" keys={LIGHT} />}>
          <AnimRow clip={props.clip} path={`${props.base}.exposure`} label={t('Exposure')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.contrast`} label={t('Contrast')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.highlights`} label={t('Highlights')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.shadows`} label={t('Shadows')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.whites`} label={t('Whites')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.blacks`} label={t('Blacks')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.brilliance`} label={t('Brilliance')} min={-100} max={100} />
        </Section>
        <Section title={t('Effects')} tools={<Reset name="effects" keys={DETAIL} />}>
          <AnimRow clip={props.clip} path={`${props.base}.sharpen`} label={t('Sharpen')} min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.clarity`} label={t('Clarity')} min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.vignette`} label={t('Vignette')} min={-100} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.fade`} label={t('Fade')} min={0} max={100} />
          <AnimRow clip={props.clip} path={`${props.base}.grain`} label={t('Grain')} min={0} max={100} />
        </Section>
      </Show>
      <Show when={sub() === 'hsl'}>
        <HslPanel clip={props.clip} base={props.base} />
        <div class="align-row">
          <button class="btn" onClick={() => reset('hsl')}>
            {t('Reset all colors')}
          </button>
        </div>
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
        <div class="align-row">
          <button class="btn" onClick={() => reset('wheels')}>
            {t('Reset wheels')}
          </button>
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
      <NumRow clip={props.clip} path={`${props.base}.hsl.${idx()}.hue`} label={t('Hue')} min={-100} max={100} />
      <NumRow
        clip={props.clip}
        path={`${props.base}.hsl.${idx()}.saturation`}
        label={t('Saturation')}
        min={-100}
        max={100}
      />
      <NumRow
        clip={props.clip}
        path={`${props.base}.hsl.${idx()}.lightness`}
        label={t('Lightness')}
        min={-100}
        max={100}
      />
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
          <PropertyRow label={t('Name')} inline>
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
      fallback={<div class="hint">{t('Drag an effect from the Effects panel onto this clip to add it.')}</div>}
    >
      <Index each={effects()}>
        {(e, i) => (
          <div class="fx-item">
            <div class="fx-head">
              <Checkbox
                value={e().enabled}
                onChange={(v) => save(effects().map((x, j) => (j === i ? { ...x, enabled: v } : x)))}
              />
              <button style={{ flex: 1, 'text-align': 'start' }} onClick={() => setOpen(i)}>
                {catalog.effects.find((d) => d.id === e().effectId)?.name ?? e().effectId}
              </button>
              <button
                class="icon-btn"
                aria-label={t('Move up')}
                disabled={i === 0}
                onClick={() => save(moveItem(effects(), i, i - 1))}
              >
                <Icon name="ArrowUp" size={13} />
              </button>
              <button
                class="icon-btn"
                title={t('Move down')}
                aria-label={t('Move down')}
                disabled={i === effects().length - 1}
                onClick={() => save(moveItem(effects(), i, i + 1))}
              >
                <Icon name="ArrowDown" size={13} />
              </button>
              <button
                class="icon-btn"
                title={t('Duplicate')}
                aria-label={t('Duplicate effect')}
                onClick={() => save(effects().flatMap((x, j) => (j === i ? [x, x] : [x])))}
              >
                <Icon name="Copy" size={13} />
              </button>
              <button
                class="icon-btn"
                title={t('Remove')}
                aria-label={t('Remove effect')}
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
 * caret), and typing is always committed: when it pauses, on blur, when the
 * selected clip changes, and when the editor is unmounted (WebKit fires no
 * blur for a focused element that is removed).
 */
