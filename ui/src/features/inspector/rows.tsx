// Generic inspector rows bound to clip property paths (PLAN §16.4).
//
// Continuous edits (slider drags, scrub-drags, colour picking) are live edits
// (`core/live`): shown at once, one undo step when they end.
import { Show, onCleanup, type JSX } from 'solid-js';
import { Slider } from '../../components/Slider';
import { NumberField } from '../../components/NumberField';
import { PropertyRow } from '../../components/PropertyRow';
import { ColorPicker } from '../../components/ColorPicker';
import { Select, Toggle } from '../../components/Controls';
import type { Clip, Color } from '../../core/ipc/model';
import { seek } from '../../core/actions';
import { beginLive, burstLive, endBurst, liveValue, type LiveEdit, type LiveStep } from '../../core/live';
import {
  adjacentKeyframe,
  evalV,
  animStepAll,
  getPath,
  kfState,
  localTime,
  mixed,
  propStepAll,
  setAnimAll,
  setPropAll,
  shownF,
  shownV,
  toggleKeyframe,
  vecStepAll,
  type AnimF,
  type AnimV,
} from '../../core/props';
import { panelTime, playhead } from '../../core/store/playback';
import { t } from '../../core/i18n';
import { rowMenu } from './rowMenu';

export interface Gesture<A extends unknown[]> {
  send: (...args: A) => void;
  start: () => void;
  end: () => void;
}

/**
 * Handlers for a control that edits continuously. `step` turns the control's
 * value into the whole gesture so far; `at` is the playhead when it began, so
 * a keyframed value stays on its frame. Values sent outside start/end (arrow
 * keys) form a burst that is committed half a second after the last one.
 */
export function gesture<A extends unknown[]>(
  label: () => string,
  step: (at: number, ...args: A) => LiveStep | null,
  kind: 'drag' | 'text' = 'drag',
): Gesture<A> {
  const key = {};
  let edit: LiveEdit | null = null;
  let at = 0;
  const show = (e: LiveEdit, args: A): void => {
    const s = step(at, ...args);
    if (s) e.update(s.commands, { overrides: s.overrides ?? {} });
  };
  const end = (): void => {
    const e = edit;
    edit = null;
    void e?.commit();
    endBurst(key);
  };
  onCleanup(end);
  return {
    start: () => {
      at = playhead();
      edit = beginLive(label(), { kind });
    },
    send: (...args) => {
      // Cancelled with Esc while the pointer is still down: ignore the rest.
      if (edit) {
        show(edit, args);
        return;
      }
      const b = burstLive(key, label());
      if (b.fresh) at = playhead();
      show(b.edit, args);
    },
    end,
  };
}

function kfNav(
  clip: () => Clip,
  path: () => string,
): Pick<Parameters<typeof PropertyRow>[0], 'onKeyframe' | 'onPrevKf' | 'onNextKf'> {
  const go = (dir: 1 | -1): void => {
    const t = adjacentKeyframe(clip(), path(), dir);
    if (t !== null) seek(t);
  };
  return { onKeyframe: () => void toggleKeyframe(clip(), path()), onPrevKf: () => go(-1), onNextKf: () => go(1) };
}

/** Slider + number row for an `Animatable<f32>` at `path`. `k` scales display units. */
export function AnimRow(props: {
  clip: Clip;
  path: string;
  label: string;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  k?: number;
  def?: number;
  log?: boolean;
  decimals?: number;
}): JSX.Element {
  const k = (): number => props.k ?? 1;
  const anim = (): AnimF | undefined => getPath(props.clip, props.path) as AnimF | undefined;
  // Effect params are materialized lazily: show the manifest default until edited.
  const shown = (): number =>
    anim() || liveValue(props.clip, props.path) !== undefined ? shownF(props.clip, props.path) * k() : (props.def ?? 0);
  const g = gesture(
    () => props.label,
    (at, v: number, delta?: number) =>
      animStepAll(props.clip, props.path, v / k(), at, delta === undefined ? undefined : delta / k()),
  );
  const reset = (): void => void setAnimAll(props.clip, props.path, (props.def ?? 0) / k());
  return (
    <PropertyRow
      label={props.label}
      onReset={reset}
      menu={() => rowMenu(props.clip, props.path, reset)}
      scrub={{
        value: shown(),
        min: props.min,
        max: props.max,
        step: props.step,
        onInput: g.send,
        onStart: g.start,
        onEnd: g.end,
      }}
      keyframe={kfState(anim(), localTime(props.clip, panelTime()))}
      {...kfNav(
        () => props.clip,
        () => props.path,
      )}
    >
      <Slider
        value={shown()}
        min={props.min}
        max={props.max}
        step={props.step}
        log={props.log}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
        onReset={reset}
        aria-label={props.label}
      />
      <NumberField
        aria-label={t('{name} value', { name: props.label })}
        value={shown()}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        unit={props.unit}
        decimals={props.decimals}
        mixed={mixed(props.clip, props.path)}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}

function ScaleSliderRow(props: {
  clip: Clip;
  path: string;
  label: string;
  value: number;
  onSend: (pct: number) => void;
  onStart: () => void;
  onEnd: () => void;
}): JSX.Element {
  const anim = (): AnimV | undefined => getPath(props.clip, props.path) as AnimV | undefined;
  const reset = (): void => void setAnimAll(props.clip, props.path, { x: 1, y: 1 });
  return (
    <PropertyRow
      label={props.label}
      onReset={reset}
      menu={() => rowMenu(props.clip, props.path, reset)}
      scrub={{
        value: props.value,
        min: 1,
        max: 2000,
        onInput: props.onSend,
        onStart: props.onStart,
        onEnd: props.onEnd,
      }}
      keyframe={kfState(anim(), localTime(props.clip, panelTime()))}
      {...kfNav(
        () => props.clip,
        () => props.path,
      )}
    >
      <Slider
        value={props.value}
        min={1}
        max={500}
        step={1}
        onInput={props.onSend}
        onStart={props.onStart}
        onEnd={props.onEnd}
        onReset={reset}
        aria-label={props.label}
      />
      <NumberField
        aria-label={t('{name} value', { name: props.label })}
        value={props.value}
        min={1}
        max={2000}
        step={1}
        unit="%"
        onInput={props.onSend}
        onStart={props.onStart}
        onEnd={props.onEnd}
      />
    </PropertyRow>
  );
}

/**
 * Scale of an `Animatable<Vec2>` in percent. With `uniform`, one slider scales
 * both axes (keeping their ratio); otherwise X and Y get their own sliders.
 */
export function ScaleRow(props: { clip: Clip; path: string; uniform: boolean }): JSX.Element {
  const v = (): { x: number; y: number } => shownV(props.clip, props.path);
  const uniformG = gesture(
    () => t('Scale'),
    (at, pct: number) => {
      const s = Math.max(0.01, pct / 100);
      return vecStepAll(
        props.clip,
        props.path,
        (c) => {
          // Keep the X:Y ratio when the axes were scaled independently before.
          const cur = shownV(c, props.path);
          return { x: s, y: s * (Math.abs(cur.x) > 1e-6 ? cur.y / cur.x : 1) };
        },
        at,
      );
    },
  );
  const axisG = gesture(
    () => t('Scale'),
    (at, axis: 'x' | 'y', pct: number) => {
      const s = Math.max(0.01, pct / 100);
      return vecStepAll(props.clip, props.path, (c) => ({ ...shownV(c, props.path), [axis]: s }), at);
    },
  );
  return (
    <Show
      when={props.uniform}
      fallback={
        <>
          <ScaleSliderRow
            clip={props.clip}
            path={props.path}
            label={t('Scale X')}
            value={Math.round(v().x * 100)}
            onSend={(p) => axisG.send('x', p)}
            onStart={axisG.start}
            onEnd={axisG.end}
          />
          <ScaleSliderRow
            clip={props.clip}
            path={props.path}
            label={t('Scale Y')}
            value={Math.round(v().y * 100)}
            onSend={(p) => axisG.send('y', p)}
            onStart={axisG.start}
            onEnd={axisG.end}
          />
        </>
      }
    >
      <ScaleSliderRow
        clip={props.clip}
        path={props.path}
        label={t('Scale')}
        value={Math.round(v().x * 100)}
        onSend={uniformG.send}
        onStart={uniformG.start}
        onEnd={uniformG.end}
      />
    </Show>
  );
}

/** X/Y fields for an `Animatable<Vec2>`; `kx`/`ky` map model units to display units. */
export function Vec2Row(props: {
  clip: Clip;
  path: string;
  label: string;
  kx: number;
  ky: number;
  def?: { x: number; y: number };
  labels?: [string, string];
  unit?: string;
}): JSX.Element {
  const anim = (): AnimV | undefined => getPath(props.clip, props.path) as AnimV | undefined;
  const v = (): { x: number; y: number } => shownV(props.clip, props.path);
  const g = gesture(
    () => props.label,
    (at, axis: 'x' | 'y', n: number, delta?: number) =>
      vecStepAll(
        props.clip,
        props.path,
        (c) => {
          const cur = shownV(c, props.path);
          const own = evalV(getPath(c, props.path) as AnimV | undefined, localTime(c, at));
          return { ...cur, [axis]: delta === undefined || c.id === props.clip.id ? n : own[axis] + delta };
        },
        at,
      ),
  );
  const differs = (): boolean => mixed(props.clip, props.path);
  const def = (): { x: number; y: number } => props.def ?? { x: 0, y: 0 };
  return (
    <PropertyRow
      label={props.label}
      onReset={() => void setAnimAll(props.clip, props.path, def())}
      menu={() => rowMenu(props.clip, props.path, () => void setAnimAll(props.clip, props.path, def()))}
      keyframe={kfState(anim(), localTime(props.clip, panelTime()))}
      {...kfNav(
        () => props.clip,
        () => props.path,
      )}
    >
      <NumberField
        label={props.labels?.[0] ?? 'X'}
        aria-label={`${props.label} ${props.labels?.[0] ?? 'X'}`}
        value={Math.round(v().x * props.kx)}
        step={1}
        width={96}
        unit={props.unit}
        mixed={differs()}
        onInput={(n, d) => g.send('x', n / props.kx, d === undefined ? undefined : d / props.kx)}
        onStart={g.start}
        onEnd={g.end}
      />
      <NumberField
        label={props.labels?.[1] ?? 'Y'}
        aria-label={`${props.label} ${props.labels?.[1] ?? 'Y'}`}
        value={Math.round(v().y * props.ky)}
        step={1}
        width={96}
        unit={props.unit}
        mixed={differs()}
        onInput={(n, d) => g.send('y', n / props.ky, d === undefined ? undefined : d / props.ky)}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}

/** Plain (non-animatable) number at `path`. */
export function NumRow(props: {
  clip: Clip;
  path: string;
  label: string;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  k?: number;
  slider?: boolean;
  decimals?: number;
  def?: number;
}): JSX.Element {
  const k = (): number => props.k ?? 1;
  const shown = (): number => (liveValue<number>(props.clip, props.path) ?? props.def ?? 0) * k();
  const g = gesture(
    () => props.label,
    (_at, v: number, delta?: number) =>
      propStepAll(props.clip, props.path, v / k(), delta === undefined ? undefined : delta / k()),
  );
  const reset = (): (() => void) | undefined =>
    props.def === undefined ? undefined : () => void setPropAll(props.clip, props.path, props.def);
  return (
    <PropertyRow
      label={props.label}
      {...(props.def === undefined ? {} : { onReset: () => reset()?.() })}
      menu={() => rowMenu(props.clip, props.path, reset())}
      scrub={{
        value: shown(),
        min: props.min,
        max: props.max,
        step: props.step,
        onInput: g.send,
        onStart: g.start,
        onEnd: g.end,
      }}
    >
      <Show when={props.slider !== false}>
        <Slider
          value={shown()}
          min={props.min}
          max={props.max}
          step={props.step}
          onInput={g.send}
          onStart={g.start}
          onEnd={g.end}
          onReset={reset()}
          aria-label={props.label}
        />
      </Show>
      <NumberField
        aria-label={t('{name} value', { name: props.label })}
        value={shown()}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        unit={props.unit}
        decimals={props.decimals}
        mixed={mixed(props.clip, props.path)}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}

export function BoolRow(props: { clip: Clip; path: string; label: string }): JSX.Element {
  return (
    <PropertyRow label={props.label} inline menu={() => rowMenu(props.clip, props.path)}>
      <span style={{ flex: 1 }} />
      <Toggle
        value={!!getPath(props.clip, props.path)}
        onChange={(v) => void setPropAll(props.clip, props.path, v)}
        aria-label={props.label}
      />
    </PropertyRow>
  );
}

export function ColorRow(props: { clip: Clip; path: string; label: string; alpha?: boolean }): JSX.Element {
  const c = (): Color => liveValue<Color>(props.clip, props.path) ?? { r: 1, g: 1, b: 1, a: 1 };
  const g = gesture(
    () => props.label,
    (_at, v: Color) => propStepAll(props.clip, props.path, v),
  );
  return (
    <PropertyRow label={props.label} inline menu={() => rowMenu(props.clip, props.path)}>
      <ColorPicker
        value={c()}
        mixed={mixed(props.clip, props.path)}
        alpha={props.alpha}
        label={props.label}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}

export interface SelectOption {
  value: string | number;
  label: string;
}

export function SelectRow(props: { clip: Clip; path: string; label: string; options: SelectOption[] }): JSX.Element {
  const value = (): string | number => {
    const v = getPath(props.clip, props.path);
    return typeof v === 'string' || typeof v === 'number' ? v : (props.options[0]?.value ?? '');
  };
  return (
    <PropertyRow label={props.label} inline menu={() => rowMenu(props.clip, props.path)}>
      <Select
        value={value()}
        options={props.options}
        mixed={mixed(props.clip, props.path)}
        aria-label={props.label}
        onChange={(v) => void setPropAll(props.clip, props.path, v)}
      />
    </PropertyRow>
  );
}

/** Slider + number for a value that is not a clip property; `step` is the whole gesture. */
export function StepRow(props: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  decimals?: number;
  def?: number;
  log?: boolean;
  onStep: (v: number) => LiveStep | null;
}): JSX.Element {
  const g = gesture(
    () => props.label,
    (_at, v: number) => props.onStep(v),
  );
  const reset = (): void => {
    if (props.def === undefined) return;
    g.start();
    g.send(props.def);
    g.end();
  };
  return (
    <PropertyRow
      label={props.label}
      {...(props.def === undefined ? {} : { onReset: reset })}
      scrub={{
        value: props.value,
        min: props.min,
        max: props.max,
        step: props.step,
        onInput: g.send,
        onStart: g.start,
        onEnd: g.end,
      }}
    >
      <Slider
        value={props.value}
        min={props.min}
        max={props.max}
        step={props.step}
        log={props.log}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
        onReset={reset}
        aria-label={props.label}
      />
      <NumberField
        aria-label={t('{name} value', { name: props.label })}
        value={props.value}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        unit={props.unit}
        decimals={props.decimals}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}
