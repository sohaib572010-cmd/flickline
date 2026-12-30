// One strip per track with sound, and the master. The effects, ducking and
// numbers of the chosen strip stand beside them.
import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Section, Select } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { PropertyRow } from '../../components/PropertyRow';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { MeterLevels } from '../../core/ipc/backend';
import type { AudioFx, Command, Duck } from '../../core/ipc/model';
import { liveOnly, type LiveStep } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { clipsOf, project, type TrackState } from '../../core/store/project';
import { capitalize, clamp } from '../../core/util';
import { FxChain } from '../inspector/audioFx';
import { StepRow, gesture } from '../inspector/rows';
import { t, t as tr } from '../../core/i18n';
import './mixer.css';

const MUTE = t('Mute track');
const SOLO = t('Solo track');

const MIN = -60;
const MAX = 12;
const ZERO_AT = 0.78;

/** Height on the fader (0 bottom, 1 top): fine around 0 dB, coarse far below. */
export const faderPos = (db: number): number =>
  db >= 0 ? ZERO_AT + (db / MAX) * (1 - ZERO_AT) : ZERO_AT * (1 - Math.sqrt(Math.min(1, db / MIN)));
export const faderDb = (pos: number): number =>
  pos >= ZERO_AT ? ((pos - ZERO_AT) / (1 - ZERO_AT)) * MAX : MIN * (1 - pos / ZERO_AT) ** 2;

const toDb = (v: number): number => (v > 1e-4 ? 20 * Math.log10(v) : -80);
const levelPos = (v: number): string => `${clamp(faderPos(clamp(toDb(v), MIN, MAX)), 0, 1) * 100}%`;
const dbText = (v: number): string => (v <= MIN ? '−∞' : `${v > 0 ? '+' : v < 0 ? '−' : ''}${Math.abs(v).toFixed(1)}`);

function hasSound(t: TrackState): boolean {
  if (t.kind === 'audio') return true;
  return (
    t.kind === 'video' &&
    (t.isMain ||
      clipsOf(t.id).some((c) =>
        c.kind.type === 'media' ? !!project.media[c.kind.media]?.info.hasAudio : c.kind.type === 'compound',
      ))
  );
}
const nameOf = (t: TrackState): string => {
  if (t.name) return t.name;
  if (t.isMain) return tr('Main');
  const same = project.trackOrder.filter((id) => project.tracks[id]?.kind === t.kind);
  return `${tr(capitalize(t.kind))} ${same.indexOf(t.id) + 1}`;
};

type Audio = { volumeDb: number; pan: number; fx: AudioFx[]; duck: Duck | null };
/** The sound of a track as the running gesture shows it. */
function audioOf(id: string): Audio {
  const t = project.tracks[id];
  return {
    volumeDb: liveOnly<number>(id, 'volumeDb') ?? t?.volumeDb ?? 0,
    pan: liveOnly<number>(id, 'pan') ?? t?.pan ?? 0,
    fx: liveOnly<AudioFx[]>(id, 'audioFx') ?? t?.audioFx ?? [],
    duck: liveOnly<Duck>(id, 'duck') ?? t?.duck ?? null,
  };
}
const audioCommand = (id: string, patch: Partial<Audio>): Command => ({
  type: 'setTrackAudio',
  id,
  audio: { ...audioOf(id), ...patch },
});
const audioStep = (id: string, patch: Partial<Audio>): LiveStep => {
  const { fx, ...rest } = patch;
  return { commands: [audioCommand(id, patch)], overrides: { [id]: { ...rest, ...(fx ? { audioFx: fx } : {}) } } };
};
const masterDb = (): number => liveOnly<number>('project', 'masterDb') ?? project.settings?.masterDb ?? 0;
const masterStep = (db: number): LiveStep | null =>
  project.settings && {
    commands: [{ type: 'setProjectSettings', settings: { ...project.settings, masterDb: db } }],
    overrides: { project: { masterDb: db } },
  };

function Fader(props: {
  label: string;
  value: number;
  meters: number[];
  onStep: (db: number) => LiveStep | null;
}): JSX.Element {
  let el!: HTMLDivElement;
  const g = gesture(
    () => t('{name} volume', { name: props.label }),
    (_at, db: number) => props.onStep(Math.round(clamp(db, MIN, MAX) * 10) / 10),
  );
  const once = (db: number): void => {
    g.start();
    g.send(db);
    g.end();
  };
  const down = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    el.focus({ preventScroll: true });
    const r = el.getBoundingClientRect();
    const from = faderPos(props.value);
    const onKnob = Math.abs((r.bottom - e.clientY) / r.height - from) < 12 / r.height;
    const base = onKnob ? from : clamp((r.bottom - e.clientY) / r.height, 0, 1);
    g.start();
    if (!onKnob) g.send(faderDb(base));
    dragPointer(el, e, {
      move: (m) => {
        const db = faderDb(clamp(base + ((e.clientY - m.clientY) / r.height) * (m.shiftKey ? 0.2 : 1), 0, 1));
        // A small rest at 0 dB.
        g.send(Math.abs(db) < 0.4 && !m.shiftKey ? 0 : db);
      },
      up: g.end,
      cancel: g.end,
    });
  };
  return (
    <div
      ref={el}
      class="fader"
      role="slider"
      tabIndex={0}
      aria-orientation="vertical"
      aria-label={t('{name} volume', { name: props.label })}
      aria-valuemin={MIN}
      aria-valuemax={MAX}
      aria-valuenow={props.value}
      aria-valuetext={`${dbText(props.value)} dB`}
      onPointerDown={down}
      onDblClick={() => once(0)}
      onKeyDown={(e) => {
        const by = e.key === 'ArrowUp' ? 1 : e.key === 'ArrowDown' ? -1 : 0;
        if (!by) return;
        e.preventDefault();
        e.stopPropagation();
        once(props.value + by * (e.shiftKey ? 0.1 : 1));
      }}
    >
      <div class="levels">
        <For each={props.meters}>
          {(v) => (
            <div class="level">
              <i style={{ 'clip-path': `inset(calc(100% - ${levelPos(v)}) 0 0 0)` }} />
            </div>
          )}
        </For>
      </div>
      <span class="zero" style={{ bottom: `${ZERO_AT * 100}%` }} />
      <span class="knob" style={{ bottom: `${faderPos(props.value) * 100}%` }} />
    </div>
  );
}

function Strip(props: { id: string; on: boolean; peak: number; onPick: () => void }): JSX.Element {
  const t = (): TrackState | undefined => project.tracks[props.id];
  const a = createMemo(() => audioOf(props.id));
  const flag = (key: 'muted' | 'solo', text: string, label: string): JSX.Element => (
    <button
      class={`ms ${key} ${t()?.[key] ? 'on' : ''}`}
      title={label}
      aria-label={label}
      aria-pressed={!!t()?.[key]}
      onClick={() => void A.run({ type: 'setTrackFlags', id: props.id, flags: { [key]: !t()?.[key] } })}
    >
      {text}
    </button>
  );
  return (
    <Show when={t()}>
      {(tr) => (
        <div class={`strip ${props.on ? 'on' : ''}`} onPointerDown={() => props.onPick()}>
          <Fader
            label={nameOf(tr())}
            value={a().volumeDb}
            meters={[props.peak]}
            onStep={(volumeDb) => audioStep(props.id, { volumeDb })}
          />
          <span class="mono db">{dbText(a().volumeDb)}</span>
          <div class="msrow">
            {flag('muted', 'M', MUTE)}
            {flag('solo', 'S', SOLO)}
          </div>
          <button class="who" title={nameOf(tr())} onClick={() => props.onPick()}>
            <Show when={a().fx.some((f) => f.enabled)}>
              <Icon name="AudioLines" size={11} />
            </Show>
            <span class="trunc" dir="auto">
              {nameOf(tr())}
            </span>
          </button>
        </div>
      )}
    </Show>
  );
}

const DUCK: Omit<Duck, 'source'> = { amount: 12, threshold: -30, attack: 40, release: 400 };

function StripDetails(props: { id: string; tracks: string[] }): JSX.Element {
  const a = createMemo(() => audioOf(props.id));
  const others = (): { value: string; label: string }[] =>
    props.tracks.flatMap((id) => {
      const t = project.tracks[id];
      return t && id !== props.id ? [{ value: id, label: nameOf(t) }] : [];
    });
  const save = (patch: Partial<Audio>): void => void A.run(audioCommand(props.id, patch), true);
  const [busy, setBusy] = createSignal(false);
  const bake = async (): Promise<void> => {
    setBusy(true);
    try {
      await A.duckToKeyframes(props.id);
    } finally {
      setBusy(false);
    }
  };
  const duckRow = (key: keyof typeof DUCK, label: string, min: number, max: number, unit: string): JSX.Element => (
    <StepRow
      label={label}
      value={a().duck?.[key] ?? DUCK[key]}
      min={min}
      max={max}
      unit={unit}
      def={DUCK[key]}
      onStep={(v) => {
        const d = a().duck;
        return d ? audioStep(props.id, { duck: { ...d, [key]: v } }) : null;
      }}
    />
  );
  return (
    <>
      <StepRow
        label={t('Pan')}
        value={a().pan * 100}
        min={-100}
        max={100}
        def={0}
        onStep={(v) => audioStep(props.id, { pan: v / 100 })}
      />
      <Section title={t('Effects')}>
        <FxChain fx={a().fx} step={(fx) => audioStep(props.id, { fx })} save={(fx) => save({ fx })} />
      </Section>
      <Section
        title={t('Ducking')}
        enabled={!!a().duck}
        onToggle={(on) => {
          const source = others()[0]?.value;
          if (!on) save({ duck: null });
          else if (source) save({ duck: { source, ...DUCK } });
        }}
      >
        <Show
          when={a().duck}
          fallback={
            <div class="hint">
              {others().length
                ? t('Turns this track down while another one is heard, such as music under a voice.')
                : t('Needs another track with sound.')}
            </div>
          }
        >
          {(d) => (
            <>
              <PropertyRow label={t('Listens to')} inline>
                <Select
                  value={d().source}
                  options={others()}
                  onChange={(source) => save({ duck: { ...d(), source } })}
                />
              </PropertyRow>
              {duckRow('amount', t('Turn down by'), 0, 40, 'dB')}
              {duckRow('threshold', t('When louder than'), -60, 0, 'dB')}
              {duckRow('attack', t('Down within'), 1, 500, 'ms')}
              {duckRow('release', t('Back up within'), 20, 3000, 'ms')}
              <div class="align-row">
                <button
                  class="btn small"
                  disabled={busy()}
                  title={t('Writes the result as volume keyframes on the clips, to change by hand')}
                  onClick={() => void bake()}
                >
                  {busy() ? t('Working…') : t('Convert to keyframes')}
                </button>
              </div>
            </>
          )}
        </Show>
      </Section>
    </>
  );
}

const TARGETS = [-14, -16, -23];

export function MixerPanel(): JSX.Element {
  const tracks = createMemo(() => project.trackOrder.filter((id) => ((t) => !!t && hasSound(t))(project.tracks[id])));
  const [picked, setPicked] = createSignal<string | null>(null);
  const [target, setTarget] = createSignal(TARGETS[0] ?? -14);
  const current = (): string | null => {
    const p = picked();
    return p && tracks().includes(p) ? p : (tracks()[0] ?? null);
  };
  const [m, setM] = createSignal<MeterLevels>({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
  // Bars fall slowly, so that a short peak can be seen.
  let held: Record<string, number> = {};
  const [peaks, setPeaks] = createSignal(held);
  onMount(() =>
    onCleanup(
      api().onMeters((v) => {
        setM(v);
        const next: Record<string, number> = {};
        const put = (key: string, x: number): void => {
          next[key] = Math.max(x, (held[key] ?? 0) * 0.86);
        };
        put('L', v.peakL);
        put('R', v.peakR);
        for (const t of v.tracks ?? []) put(t.track, t.peak);
        held = next;
        setPeaks(next);
      }),
    ),
  );
  const lufs = (v: number | null | undefined): string => (v == null || v < -70 ? '–' : v.toFixed(1));
  const off = (): number | null => {
    const v = m().integrated;
    return v == null || v < -70 ? null : v - target();
  };
  return (
    <div class="mixer">
      <div class="strips">
        <For each={tracks()}>
          {(id) => <Strip id={id} on={current() === id} peak={peaks()[id] ?? 0} onPick={() => setPicked(id)} />}
        </For>
        <div class="strip master">
          <Fader label={t('Master')} value={masterDb()} meters={[peaks().L ?? 0, peaks().R ?? 0]} onStep={masterStep} />
          <span class="mono db">{dbText(masterDb())}</span>
          <span class="who">{t('Master')}</span>
        </div>
        <div class="loud">
          <span class="muted">{t('Loudness (LUFS)')}</span>
          <dl class="mono">
            <dt>{t('Momentary')}</dt>
            <dd>{lufs(m().momentary)}</dd>
            <dt>{t('Short term')}</dt>
            <dd>{lufs(m().shortTerm)}</dd>
            <dt>{t('Since start')}</dt>
            <dd class={((o) => (o === null ? '' : Math.abs(o) <= 1 ? 'good' : o > 0 ? 'hot' : ''))(off())}>
              {lufs(m().integrated)}
            </dd>
          </dl>
          <Select
            aria-label={t('Loudness target')}
            value={target()}
            options={[
              { value: -14, label: '−14 streaming' },
              { value: -16, label: '−16 podcast' },
              { value: -23, label: '−23 broadcast' },
            ]}
            onChange={setTarget}
          />
        </div>
      </div>
      <div class="strip-details">
        <Show when={current()} keyed fallback={<div class="hint">{t('Add a clip with sound to mix it here.')}</div>}>
          {(id) => <StripDetails id={id} tracks={tracks()} />}
        </Show>
      </div>
    </div>
  );
}
