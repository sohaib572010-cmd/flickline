// Voice-over: the level shows before anything is recorded, the project plays
// along, and every take is a clip of its own.
import { Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Checkbox, Select } from '../components/Controls';
import { Icon } from '../components/Icon';
import { NumberField } from '../components/NumberField';
import { api } from '../core/ipc';
import type { MeterLevels } from '../core/ipc/backend';
import type { AppSettings } from '../core/ipc/model';
import { pref, setPref } from '../core/library';
import { playhead } from '../core/store/playback';
import { fps } from '../core/store/project';
import { select, toast } from '../core/store/ui';
import { t, tMessage } from '../core/i18n';
import { formatTimecode } from '../core/time';

const dB = (v: number): number => (v > 0 ? 20 * Math.log10(v) : -90);
/** Where a level sits on a meter that shows 60 dB. */
const place = (v: number): number => Math.max(0, Math.min(1, 1 + dB(v) / 60)) * 100;

export function VoiceDialog(props: { onClose: () => void }): JSX.Element {
  const [state, setState] = createSignal<'idle' | 'count' | 'recording'>('idle');
  const [count, setCount] = createSignal(3);
  const [elapsed, setElapsed] = createSignal(0);
  const [level, setLevel] = createSignal<[number, number]>([0, 0]);
  const [clipped, setClipped] = createSignal(false);
  const [silent, setSilent] = createSignal(false);
  const [error, setError] = createSignal('');
  const [takes, setTakes] = createSignal(0);
  const [settings, setSettings] = createSignal<AppSettings | null>(null);
  const [devices, setDevices] = createSignal<string[]>([]);
  const on = (key: string, dflt: string): boolean => pref(`voice.${key}`, dflt) === '1';
  const put = (key: string, v: boolean): void => setPref(`voice.${key}`, v ? '1' : '0');
  let timer = 0;
  let heard = 0;

  const arm = async (): Promise<void> => {
    setError('');
    heard = performance.now();
    try {
      await api().armRecording(true);
    } catch (e) {
      setError(tMessage(e));
    }
  };

  onMount(() => {
    const un = api().onMeters((m: MeterLevels) => {
      if (state() === 'idle' || state() === 'count' || state() === 'recording') setLevel([m.peakL, m.peakR]);
      const top = Math.max(m.peakL, m.peakR);
      if (top >= 0.99) setClipped(true);
      if (top > 0.001) heard = performance.now();
      setSilent(performance.now() - heard > 3000);
    });
    void arm();
    void api().getSettings().then(setSettings);
    void api().listInputDevices().then(setDevices);
    onCleanup(() => {
      un();
      window.clearInterval(timer);
      const running = state() === 'recording';
      void (running ? api().stopRecording(on('replace', '1')) : Promise.resolve(null))
        .catch(() => null)
        .then(() => api().armRecording(false))
        .catch(() => undefined);
    });
  });

  const update = async (patch: Partial<AppSettings['audio']>): Promise<void> => {
    const cur = settings();
    if (!cur) return;
    const next = { ...cur, audio: { ...cur.audio, ...patch } };
    setSettings(next);
    try {
      await api().setSettings(next);
      if (!('inputDevice' in patch)) return;
      await api().armRecording(false);
      await arm();
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const capture = async (): Promise<void> => {
    try {
      setClipped(false);
      await api().startRecording(on('play', '1'));
      const from = performance.now();
      setElapsed(0);
      setState('recording');
      timer = window.setInterval(() => setElapsed((performance.now() - from) / 1000), 100);
    } catch (e) {
      toast(String(e), 'error');
      setState('idle');
    }
  };
  const start = (): void => {
    if (!on('count', '1')) {
      void capture();
      return;
    }
    setState('count');
    setCount(3);
    timer = window.setInterval(() => {
      setCount((c) => c - 1);
      if (count() > 0) return;
      window.clearInterval(timer);
      void capture();
    }, 1000);
  };
  const stop = async (): Promise<void> => {
    window.clearInterval(timer);
    const was = state();
    setState('idle');
    if (was !== 'recording') return;
    try {
      const id = await api().stopRecording(on('replace', '1'));
      if (!id) return;
      setTakes((n) => n + 1);
      select([id]);
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const meter = (side: 0 | 1): JSX.Element => (
    <div
      class="voice-meter"
      role="meter"
      aria-label={side ? t('Right level') : t('Left level')}
      aria-valuenow={dB(level()[side])}
    >
      <div style={{ 'clip-path': `inset(0 ${100 - place(level()[side])}% 0 0)` }} />
    </div>
  );

  return (
    <div
      class="voice-card"
      role="dialog"
      aria-label={t('Record voice-over')}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          if (state() === 'idle') props.onClose();
          else void stop();
        }
      }}
    >
      <div class="voice-head">
        <b>{t('Record voice-over')}</b>
        <span class="mono voice-time" classList={{ on: state() === 'recording' }}>
          <Show when={state() === 'recording'} fallback={formatTimecode(playhead(), fps())}>
            ● {elapsed().toFixed(1)} s
          </Show>
        </span>
        <button class="icon-btn" aria-label={t('Close')} title={t('Close')} onClick={props.onClose}>
          <Icon name="X" size={14} />
        </button>
      </div>
      {meter(0)}
      {meter(1)}
      <div class="voice-note" role="status">
        <Show when={error()} fallback={<VoiceHint clipped={clipped()} silent={silent()} takes={takes()} />}>
          <span class="bad">{error()}</span>
          <button class="btn sm" onClick={() => void arm()}>
            {t('Try again')}
          </button>
        </Show>
      </div>
      <div class="voice-row">
        <Show
          when={state() === 'idle'}
          fallback={
            <button
              class="btn primary voice-go"
              ref={(el) => queueMicrotask(() => el.focus())}
              onClick={() => void stop()}
            >
              <Icon name="Square" size={14} /> {state() === 'count' ? t('Starts in {n}', { n: count() }) : t('Stop')}
            </button>
          }
        >
          <button
            class="btn primary voice-go"
            ref={(el) => queueMicrotask(() => el.focus())}
            disabled={!!error()}
            onClick={start}
          >
            <Icon name="Mic" size={14} /> {t('Record from the playhead')}
          </button>
        </Show>
        <Select
          aria-label={t('Microphone')}
          value={settings()?.audio.inputDevice ?? ''}
          options={[{ value: '', label: t('Default microphone') }, ...devices().map((d) => ({ value: d, label: d }))]}
          onChange={(v) => void update({ inputDevice: v || null })}
        />
      </div>
      <div class="voice-opts">
        <Checkbox value={on('count', '1')} onChange={(v) => put('count', v)} label={t('Count in')} />
        <Checkbox
          value={on('play', '1')}
          onChange={(v) => put('play', v)}
          label={t('Play the project (use headphones)')}
        />
        <Checkbox
          value={on('replace', '1')}
          onChange={(v) => put('replace', v)}
          label={t('Turn off earlier takes here')}
        />
        <label title={t('The delay of the sound card is taken out already. Raise this if your voice is still late.')}>
          {t('Move earlier')}
          <NumberField
            aria-label={t('Move recordings earlier')}
            value={settings()?.audio.recordOffsetMs ?? 0}
            min={-500}
            max={500}
            unit="ms"
            decimals={0}
            onInput={(v) => void update({ recordOffsetMs: Math.round(v) })}
          />
        </label>
      </div>
    </div>
  );
}

function VoiceHint(props: { clipped: boolean; silent: boolean; takes: number }): JSX.Element {
  return (
    <Show
      when={props.clipped}
      fallback={
        <span class="muted">
          {props.silent
            ? t('Nothing is heard from this microphone')
            : props.takes
              ? t('{n} takes recorded, each on a track of its own', { n: props.takes })
              : t('Speak to check the level')}
        </span>
      }
    >
      <span class="bad">{t('Too loud, the sound is cut off')}</span>
    </Show>
  );
}
