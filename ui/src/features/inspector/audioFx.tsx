// The effect chain of a clip or a track, and how a track ducks under another.
import { Index, Show, createSignal, type JSX } from 'solid-js';
import { Checkbox, Menu, Select } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { PropertyRow } from '../../components/PropertyRow';
import type { AudioFx, AudioFxKind, EqBand } from '../../core/ipc/model';
import type { LiveStep } from '../../core/live';
import { StepRow } from './rows';
import { t } from '../../core/i18n';
import { moveItem } from './panels';

type Kind = AudioFxKind['type'];
interface Param {
  key: string;
  label: string;
  min: number;
  max: number;
  def: number;
  step?: number;
  unit?: string;
  log?: boolean;
  /** Shown = stored × k. */
  k?: number;
}
const BANDS: EqBand[] = [
  { frequency: 100, gain: 0, q: 0.7 },
  { frequency: 500, gain: 0, q: 1 },
  { frequency: 2500, gain: 0, q: 1 },
  { frequency: 8000, gain: 0, q: 0.7 },
];
const DB = { unit: 'dB', step: 0.5 };
const MS = { unit: 'ms', step: 1 };
const PCT = { unit: '%', k: 100 };

export const AUDIO_FX: { type: Kind; name: string; params: Param[] }[] = [
  { type: 'eq', name: t('Equalizer'), params: [] },
  {
    type: 'compressor',
    name: t('Compressor'),
    params: [
      { key: 'threshold', label: t('Threshold'), min: -60, max: 0, def: -20, ...DB },
      { key: 'ratio', label: t('Ratio'), min: 1, max: 20, def: 3, step: 0.1, unit: ':1' },
      { key: 'attack', label: t('Attack'), min: 0.1, max: 200, def: 10, ...MS, log: true },
      { key: 'release', label: t('Release'), min: 10, max: 2000, def: 150, ...MS, log: true },
      { key: 'makeup', label: t('Make-up gain'), min: 0, max: 24, def: 3, ...DB },
    ],
  },
  {
    type: 'limiter',
    name: t('Limiter'),
    params: [
      { key: 'ceiling', label: t('Ceiling'), min: -24, max: 0, def: -1, ...DB },
      { key: 'release', label: t('Release'), min: 10, max: 1000, def: 100, ...MS, log: true },
    ],
  },
  {
    type: 'gate',
    name: t('Noise gate'),
    params: [
      { key: 'threshold', label: t('Threshold'), min: -80, max: 0, def: -45, ...DB },
      { key: 'attack', label: t('Attack'), min: 0.1, max: 100, def: 2, ...MS, log: true },
      { key: 'release', label: t('Release'), min: 10, max: 2000, def: 150, ...MS, log: true },
    ],
  },
  {
    type: 'deEsser',
    name: t('De-esser'),
    params: [
      { key: 'frequency', label: t('Frequency'), min: 2000, max: 12000, def: 6000, step: 100, unit: 'Hz' },
      { key: 'amount', label: t('Amount'), min: 0, max: 100, def: 0.5, ...PCT },
    ],
  },
  {
    type: 'reverb',
    name: t('Reverb'),
    params: [
      { key: 'size', label: t('Room size'), min: 0, max: 100, def: 0.5, ...PCT },
      { key: 'damping', label: t('Damping'), min: 0, max: 100, def: 0.5, ...PCT },
      { key: 'mix', label: t('Mix'), min: 0, max: 100, def: 0.25, ...PCT },
    ],
  },
  {
    type: 'delay',
    name: t('Delay'),
    params: [
      { key: 'time', label: t('Time'), min: 10, max: 2000, def: 300, ...MS },
      { key: 'feedback', label: t('Feedback'), min: 0, max: 95, def: 0.35, ...PCT },
      { key: 'mix', label: t('Mix'), min: 0, max: 100, def: 0.25, ...PCT },
    ],
  },
  {
    type: 'pitch',
    name: t('Pitch'),
    params: [{ key: 'semitones', label: t('Semitones'), min: -12, max: 12, def: 0, step: 0.1 }],
  },
];

export function newFx(type: Kind): AudioFx {
  const def = AUDIO_FX.find((f) => f.type === type);
  const kind =
    type === 'eq'
      ? { type, lowCut: 0, bands: BANDS.map((b) => ({ ...b })), highCut: 0 }
      : { type, ...Object.fromEntries((def?.params ?? []).map((p) => [p.key, p.def])) };
  return { enabled: true, kind: kind as AudioFxKind };
}

const VOICE: AudioFx[] = [
  {
    enabled: true,
    kind: {
      type: 'eq',
      lowCut: 80,
      highCut: 0,
      bands: [
        { frequency: 200, gain: -2, q: 1 },
        { frequency: 500, gain: 0, q: 1 },
        { frequency: 3500, gain: 3, q: 0.8 },
        { frequency: 10000, gain: 1.5, q: 0.7 },
      ],
    },
  },
  { enabled: true, kind: { type: 'compressor', threshold: -22, ratio: 3, attack: 8, release: 140, makeup: 4 } },
  { enabled: true, kind: { type: 'deEsser', frequency: 6500, amount: 0.4 } },
];

export function FxChain(props: {
  fx: AudioFx[];
  step: (fx: AudioFx[]) => LiveStep;
  save: (fx: AudioFx[]) => void;
}): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const [open, setOpen] = createSignal(0);
  const change = (i: number, kind: AudioFxKind): LiveStep =>
    props.step(props.fx.map((f, j) => (j === i ? { ...f, kind } : f)));
  const add = (list: AudioFx[]): void => {
    setOpen(props.fx.length);
    props.save([...props.fx, ...list]);
  };
  return (
    <div class="fx-chain">
      <Index each={props.fx}>
        {(f, i) => {
          const def = () => AUDIO_FX.find((d) => d.type === f().kind.type);
          const values = (): Record<string, number> => f().kind as unknown as Record<string, number>;
          return (
            <div class="fx-item">
              <div class="fx-head">
                <Checkbox
                  value={f().enabled}
                  onChange={(enabled) => props.save(props.fx.map((x, j) => (j === i ? { ...x, enabled } : x)))}
                />
                <button class="fx-name" onClick={() => setOpen(open() === i ? -1 : i)}>
                  {def()?.name}
                </button>
                <button
                  class="icon-btn"
                  aria-label={t('Move up')}
                  disabled={i === 0}
                  onClick={() => props.save(moveItem(props.fx, i, i - 1))}
                >
                  <Icon name="ArrowUp" size={13} />
                </button>
                <button
                  class="icon-btn"
                  aria-label={t('Remove effect')}
                  onClick={() => props.save(props.fx.filter((_, j) => j !== i))}
                >
                  <Icon name="Trash2" size={13} />
                </button>
              </div>
              <Show when={open() === i}>
                <Show when={f().kind.type === 'eq'}>
                  <Equalizer kind={f().kind as Extract<AudioFxKind, { type: 'eq' }>} step={(k) => change(i, k)} />
                </Show>
                <Index each={def()?.params ?? []}>
                  {(p) => (
                    <StepRow
                      label={p().label}
                      value={(values()[p().key] ?? p().def) * (p().k ?? 1)}
                      min={p().min}
                      max={p().max}
                      step={p().step ?? 1}
                      decimals={(p().step ?? 1) < 1 ? 1 : 0}
                      unit={p().unit ?? ''}
                      log={!!p().log}
                      def={p().def * (p().k ?? 1)}
                      onStep={(v) => change(i, { ...f().kind, [p().key]: v / (p().k ?? 1) })}
                    />
                  )}
                </Index>
              </Show>
            </div>
          );
        }}
      </Index>
      <div class="align-row">
        <button
          class="btn small"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            setMenu({ x: r.left, y: r.bottom + 4 });
          }}
        >
          <Icon name="Plus" size={13} /> {t('Add effect')}
        </button>
        <Show when={!props.fx.length}>
          <button
            class="btn small"
            title={t('Equalizer, compressor and de-esser for speech')}
            onClick={() => add(VOICE)}
          >
            {t('Clear voice')}
          </button>
        </Show>
      </div>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            onClose={() => setMenu(null)}
            items={AUDIO_FX.map((f) => ({ label: f.name, action: () => add([newFx(f.type)]) }))}
          />
        )}
      </Show>
    </div>
  );
}

type Eq = Extract<AudioFxKind, { type: 'eq' }>;

function Equalizer(props: { kind: Eq; step: (k: Eq) => LiveStep }): JSX.Element {
  const [band, setBand] = createSignal(0);
  const b = (): EqBand => props.kind.bands[band()] ?? BANDS[0] ?? { frequency: 100, gain: 0, q: 1 };
  const put = (x: Partial<EqBand>): LiveStep =>
    props.step({
      ...props.kind,
      bands: props.kind.bands.map((o, j) => (j === band() ? { ...o, ...x } : o)) as Eq['bands'],
    });
  return (
    <>
      <EqCurve kind={props.kind} />
      <PropertyRow label={t('Band')} inline>
        <Select
          value={band()}
          options={props.kind.bands.map((x, i) => ({
            value: i,
            label: `${i + 1}: ${x.frequency >= 1000 ? `${Math.round(x.frequency / 100) / 10} kHz` : `${Math.round(x.frequency)} Hz`}`,
          }))}
          onChange={setBand}
        />
      </PropertyRow>
      <StepRow
        label={t('Frequency')}
        value={b().frequency}
        min={20}
        max={20000}
        log
        unit="Hz"
        onStep={(frequency) => put({ frequency })}
      />
      <StepRow
        label={t('Gain')}
        value={b().gain}
        min={-18}
        max={18}
        step={0.5}
        decimals={1}
        unit="dB"
        def={0}
        onStep={(gain) => put({ gain })}
      />
      <StepRow
        label={t('Width (Q)')}
        value={b().q}
        min={0.2}
        max={10}
        step={0.1}
        decimals={1}
        log
        def={1}
        onStep={(q) => put({ q })}
      />
      <StepRow
        label={t('Low cut')}
        value={props.kind.lowCut}
        min={0}
        max={500}
        unit="Hz"
        def={0}
        onStep={(lowCut) => props.step({ ...props.kind, lowCut })}
      />
      <StepRow
        label={t('High cut (0 = off)')}
        value={props.kind.highCut}
        min={0}
        max={20000}
        step={100}
        unit="Hz"
        def={0}
        onStep={(highCut) => props.step({ ...props.kind, highCut: highCut > 0 ? Math.max(1000, highCut) : 0 })}
      />
    </>
  );
}

/** Gain in dB of a peaking filter at `f` (RBJ, as `cl_audio::dsp`). */
function bandDb(b: EqBand, f: number): number {
  const rate = 48000;
  const a = 10 ** (b.gain / 40);
  const w0 = (2 * Math.PI * Math.min(b.frequency, 20000)) / rate;
  const alpha = Math.sin(w0) / (2 * b.q);
  const w = (2 * Math.PI * f) / rate;
  const cos0 = -2 * Math.cos(w0);
  const mag = (b0: number, b1: number, b2: number): number =>
    Math.hypot(b0 + b1 * Math.cos(w) + b2 * Math.cos(2 * w), b1 * Math.sin(w) + b2 * Math.sin(2 * w));
  return 20 * Math.log10(mag(1 + alpha * a, cos0, 1 - alpha * a) / mag(1 + alpha / a, cos0, 1 - alpha / a));
}

function EqCurve(props: { kind: Eq }): JSX.Element {
  const [W, H] = [280, 90];
  const y = (db: number): number => H / 2 - (Math.max(-20, Math.min(20, db)) / 20) * (H / 2);
  const d = (): string =>
    Array.from({ length: 71 }, (_, i) => {
      const f = 20 * 1000 ** (i / 70);
      const { lowCut, highCut } = props.kind;
      // Second-order cuts: -12 dB per octave.
      const cut =
        (lowCut > 0 ? -10 * Math.log10(1 + (lowCut / f) ** 4) : 0) +
        (highCut > 0 ? -10 * Math.log10(1 + (f / highCut) ** 4) : 0);
      const db = props.kind.bands.reduce((s, b) => s + bandDb(b, f), cut);
      return `${i ? 'L' : 'M'}${((i / 70) * W).toFixed(1)} ${y(db).toFixed(1)}`;
    }).join('');
  return (
    <svg class="eq-curve" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={t('Equalizer curve')}>
      <line x1={0} x2={W} y1={H / 2} y2={H / 2} />
      <path d={d()} />
    </svg>
  );
}
