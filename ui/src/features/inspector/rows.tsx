// Generic inspector rows bound to clip property paths (PLAN §16.4).
//
// Continuous edits (slider drags, scrub-drags, colour picking) are wrapped in a
// model transaction so that one gesture is one undo step (PLAN §15). Commands
// are serialized by `core/actions`, so `commitTxn()` always runs after the last
// throttled update of the gesture has been applied.
import { Show, createSignal, type JSX } from 'solid-js';
import { Slider } from '../../components/Slider';
import { NumberField } from '../../components/NumberField';
import { PropertyRow } from '../../components/PropertyRow';
import { ColorField, Select, Toggle } from '../../components/Controls';
import type { Clip, Color } from '../../core/ipc/model';
import { beginTxn, commitTxn, seek } from '../../core/actions';
import {
  adjacentKeyframe,
  evalF,
  evalV,
  getPath,
  kfState,
  localTime,
  setAnim,
  setProp,
  toggleKeyframe,
  type AnimF,
  type AnimV,
} from '../../core/props';
import { rafThrottle } from '../../core/util';
import { playhead } from '../../core/store/playback';

/** A throttled setter plus gesture start/end handlers that bracket a transaction. */
export function gesture<A extends unknown[]>(
  label: () => string,
  apply: (...args: A) => void,
): { send: ((...args: A) => void) & { flush: () => void }; start: () => void; end: () => void } {
  const send = rafThrottle(apply);
  return {
    send,
    start: () => void beginTxn(label()),
    end: () => {
      send.flush();
      void commitTxn();
    },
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
  const [live, setLive] = createSignal<number | null>(null);
  const k = (): number => props.k ?? 1;
  const anim = (): AnimF | undefined => getPath(props.clip, props.path) as AnimF | undefined;
  const stored = (): number => {
    void playhead();
    const a = anim();
    // Effect params are materialized lazily: show the manifest default until edited.
    return a ? evalF(a, localTime(props.clip)) * k() : (props.def ?? 0);
  };
  const shown = (): number => live() ?? stored();
  const g = gesture(
    () => props.label,
    (v: number) => void setAnim(props.clip, props.path, v / k()),
  );
  const onInput = (v: number): void => {
    setLive(v);
    g.send(v);
  };
  const onEnd = (): void => {
    g.end();
    setLive(null);
  };
  return (
    <PropertyRow
      label={props.label}
      onReset={() => {
        setLive(null);
        void setAnim(props.clip, props.path, (props.def ?? 0) / k());
      }}
      keyframe={kfState(anim(), localTime(props.clip))}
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
        onInput={onInput}
        onStart={g.start}
        onEnd={onEnd}
        aria-label={props.label}
      />
      <NumberField
        value={shown()}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        unit={props.unit}
        decimals={props.decimals}
        onInput={onInput}
        onStart={g.start}
        onEnd={onEnd}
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
  const [live, setLive] = createSignal<number | null>(null);
  const anim = (): AnimV | undefined => getPath(props.clip, props.path) as AnimV | undefined;
  const shown = (): number => live() ?? props.value;
  const onInput = (pct: number): void => {
    setLive(pct);
    props.onSend(pct);
  };
  const onEnd = (): void => {
    props.onEnd();
    setLive(null);
  };
  return (
    <PropertyRow
      label={props.label}
      onReset={() => {
        setLive(null);
        void setAnim(props.clip, props.path, { x: 1, y: 1 });
      }}
      keyframe={kfState(anim(), localTime(props.clip))}
      {...kfNav(
        () => props.clip,
        () => props.path,
      )}
    >
      <Slider
        value={shown()}
        min={1}
        max={500}
        step={1}
        onInput={onInput}
        onStart={props.onStart}
        onEnd={onEnd}
        aria-label={props.label}
      />
      <NumberField
        value={shown()}
        min={1}
        max={2000}
        step={1}
        unit="%"
        onInput={onInput}
        onStart={props.onStart}
        onEnd={onEnd}
      />
    </PropertyRow>
  );
}

/**
 * Scale of an `Animatable<Vec2>` in percent. With `uniform`, one slider scales
 * both axes (keeping their ratio); otherwise X and Y get their own sliders.
 */
export function ScaleRow(props: { clip: Clip; path: string; uniform: boolean }): JSX.Element {
  const anim = (): AnimV | undefined => getPath(props.clip, props.path) as AnimV | undefined;
  const v = (): { x: number; y: number } => {
    void playhead();
    return evalV(anim(), localTime(props.clip));
  };
  const uniformG = gesture(
    () => 'Scale',
    (pct: number) => {
      const cur = v();
      const s = Math.max(0.01, pct / 100);
      // Keep the X:Y ratio when the axes were scaled independently before.
      const ratio = Math.abs(cur.x) > 1e-6 ? cur.y / cur.x : 1;
      void setAnim(props.clip, props.path, { x: s, y: s * ratio });
    },
  );
  const axisG = gesture(
    () => 'Scale',
    (axis: 'x' | 'y', pct: number) => {
      const cur = v();
      const s = Math.max(0.01, pct / 100);
      void setAnim(props.clip, props.path, axis === 'x' ? { x: s, y: cur.y } : { x: cur.x, y: s });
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
            label="Scale X"
            value={Math.round(v().x * 100)}
            onSend={(p) => axisG.send('x', p)}
            onStart={axisG.start}
            onEnd={axisG.end}
          />
          <ScaleSliderRow
            clip={props.clip}
            path={props.path}
            label="Scale Y"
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
        label="Scale"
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
  const v = (): { x: number; y: number } => {
    void playhead();
    return evalV(anim(), localTime(props.clip));
  };
  const g = gesture(
    () => props.label,
    (x: number, y: number) => void setAnim(props.clip, props.path, { x, y }),
  );
  const def = (): { x: number; y: number } => props.def ?? { x: 0, y: 0 };
  return (
    <PropertyRow
      label={props.label}
      onReset={() => void setAnim(props.clip, props.path, def())}
      keyframe={kfState(anim(), localTime(props.clip))}
      {...kfNav(
        () => props.clip,
        () => props.path,
      )}
    >
      <NumberField
        label={props.labels?.[0] ?? 'X'}
        value={Math.round(v().x * props.kx)}
        step={1}
        width={96}
        unit={props.unit}
        onInput={(n) => g.send(n / props.kx, v().y)}
        onStart={g.start}
        onEnd={g.end}
      />
      <NumberField
        label={props.labels?.[1] ?? 'Y'}
        value={Math.round(v().y * props.ky)}
        step={1}
        width={96}
        unit={props.unit}
        onInput={(n) => g.send(v().x, n / props.ky)}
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
  const [live, setLive] = createSignal<number | null>(null);
  const k = (): number => props.k ?? 1;
  const stored = (): number => ((getPath(props.clip, props.path) as number | undefined) ?? props.def ?? 0) * k();
  const shown = (): number => live() ?? stored();
  const g = gesture(
    () => props.label,
    (v: number) => void setProp(props.clip, props.path, v / k()),
  );
  const onInput = (v: number): void => {
    setLive(v);
    g.send(v);
  };
  const onEnd = (): void => {
    g.end();
    setLive(null);
  };
  return (
    <PropertyRow
      label={props.label}
      {...(props.def !== undefined
        ? {
            onReset: () => {
              setLive(null);
              void setProp(props.clip, props.path, props.def);
            },
          }
        : {})}
    >
      <Show when={props.slider !== false}>
        <Slider
          value={shown()}
          min={props.min}
          max={props.max}
          step={props.step}
          onInput={onInput}
          onStart={g.start}
          onEnd={onEnd}
          aria-label={props.label}
        />
      </Show>
      <NumberField
        value={shown()}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        unit={props.unit}
        decimals={props.decimals}
        onInput={onInput}
        onStart={g.start}
        onEnd={onEnd}
      />
    </PropertyRow>
  );
}

export function BoolRow(props: { clip: Clip; path: string; label: string }): JSX.Element {
  return (
    <PropertyRow label={props.label} inline>
      <span style={{ flex: 1 }} />
      <Toggle
        value={!!getPath(props.clip, props.path)}
        onChange={(v) => void setProp(props.clip, props.path, v)}
        aria-label={props.label}
      />
    </PropertyRow>
  );
}

export const hexOf = (c: Color | undefined): string => {
  if (!c) return '#ffffff';
  const q = (v: number): string =>
    Math.round(Math.max(0, Math.min(1, v)) * 255)
      .toString(16)
      .padStart(2, '0');
  return `#${q(c.r)}${q(c.g)}${q(c.b)}`;
};
export const colorOf = (hex: string, a = 1): Color => ({
  r: parseInt(hex.slice(1, 3), 16) / 255,
  g: parseInt(hex.slice(3, 5), 16) / 255,
  b: parseInt(hex.slice(5, 7), 16) / 255,
  a,
});

export function ColorRow(props: { clip: Clip; path: string; label: string }): JSX.Element {
  const c = (): Color | undefined => getPath(props.clip, props.path) as Color | undefined;
  const g = gesture(
    () => props.label,
    (hex: string) => void setProp(props.clip, props.path, colorOf(hex, c()?.a ?? 1)),
  );
  return (
    <PropertyRow label={props.label} inline>
      <ColorField value={hexOf(c())} onChange={g.send} onStart={g.start} onEnd={g.end} />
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
    <PropertyRow label={props.label} inline>
      <Select value={value()} options={props.options} onChange={(v) => void setProp(props.clip, props.path, v)} />
    </PropertyRow>
  );
}
