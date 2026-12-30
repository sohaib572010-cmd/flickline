// Keyframe graph panel (Alt+K, PLAN §16.4 / §17.2): value curves of the
// selected clip's animated properties, keyframe retiming by drag, easing
// presets and a cubic-bezier handle editor for the selected keyframe.
import { For, Show, createMemo, createSignal, type JSX } from 'solid-js';
import { Select } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import type { Clip, Interp } from '../../core/ipc/model';
import { run, seek, selectedClips } from '../../core/actions';
import { beginLive, live, liveOnly, type LiveEdit } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { gesture } from '../inspector/rows';
import { animatedProps, evalF, evalV, getPath, type AnimF, type AnimV, type AnimatedProp } from '../../core/props';
import { EASE_PRESETS, applyInterp, interpFromKey } from '../../core/easing';
import { playhead } from '../../core/store/playback';
import { setUi, ui } from '../../core/store/ui';
import { clamp } from '../../core/util';
import { t, t as tr } from '../../core/i18n';
import './keyframes.css';

const W = 1000;
const H = 140;
const PAD = 12;
const SAMPLES = 160;

type Kf = { id: string; t: number; value: number | { x: number; y: number }; interp?: Interp };

/** Interp choice shown in the selector. */
export function interpKey(i: Interp | undefined): string {
  if (!i || i.type === 'linear') return 'linear';
  if (i.type === 'hold') return 'hold';
  if (i.type === 'bezier') return 'bezier';
  return i.preset;
}

/** Value range covering every sampled value with 10 % headroom. */
export function valueRange(values: number[]): [number, number] {
  let lo = Math.min(...values);
  let hi = Math.max(...values);
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return [0, 1];
  if (hi - lo < 1e-6) {
    lo -= 0.5;
    hi += 0.5;
  }
  const pad = (hi - lo) * 0.1;
  return [lo - pad, hi + pad];
}

function BezierEditor(props: {
  interp: Extract<Interp, { type: 'bezier' }>;
  onChange: (i: Interp) => void;
  onStart: () => void;
  onEnd: () => void;
}): JSX.Element {
  let svg!: SVGSVGElement;
  const S = 120;
  const drag = (which: 'out' | 'in', e: PointerEvent): void => {
    e.preventDefault();
    props.onStart();
    dragPointer(svg, e, {
      move: (ev) => {
        const r = svg.getBoundingClientRect();
        const x = clamp((ev.clientX - r.left) / r.width, 0, 1);
        // Allow overshoot (back/anticipation) vertically.
        const y = clamp(1 - (ev.clientY - r.top) / r.height, -0.5, 1.5);
        props.onChange({ ...props.interp, [which]: { x: Math.round(x * 100) / 100, y: Math.round(y * 100) / 100 } });
      },
      up: props.onEnd,
      cancel: props.onEnd,
    });
  };
  const px = (v: { x: number; y: number }): [number, number] => [v.x * S, (1 - v.y) * S];
  const curve = (): string =>
    Array.from({ length: 41 }, (_, i) => {
      const x = i / 40;
      return `${i ? 'L' : 'M'} ${x * S} ${(1 - applyInterp(props.interp, x)) * S}`;
    }).join(' ');
  return (
    <svg ref={svg} class="bezier" viewBox={`-10 -30 ${S + 20} ${S + 60}`} width={S + 20} height={S + 60}>
      <rect x={0} y={0} width={S} height={S} class="frame" />
      <line x1={0} y1={S} x2={px(props.interp.out)[0]} y2={px(props.interp.out)[1]} class="arm" />
      <line x1={S} y1={0} x2={px(props.interp.in)[0]} y2={px(props.interp.in)[1]} class="arm" />
      <path d={curve()} class="curve" />
      <circle
        cx={px(props.interp.out)[0]}
        cy={px(props.interp.out)[1]}
        r={6}
        class="knob"
        onPointerDown={(e) => drag('out', e)}
      />
      <circle
        cx={px(props.interp.in)[0]}
        cy={px(props.interp.in)[1]}
        r={6}
        class="knob"
        onPointerDown={(e) => drag('in', e)}
      />
    </svg>
  );
}

export function KeyframePanel(): JSX.Element {
  const clip = (): Clip | undefined => selectedClips()[0];
  const props = createMemo((): AnimatedProp[] => {
    const c = clip();
    return c ? animatedProps(c) : [];
  });
  const [picked, setPicked] = createSignal<string | null>(null);
  const prop = (): AnimatedProp | undefined => props().find((p) => p.path === picked()) ?? props()[0];
  const anim = (): (AnimF & AnimV) | undefined => {
    const c = clip();
    const p = prop();
    return c && p ? (getPath(c, p.path) as AnimF & AnimV) : undefined;
  };
  // A keyframe being dragged or bent is shown where the gesture has it.
  const keyframes = (): Kf[] => {
    const c = clip();
    const stored: Kf[] = anim()?.keyframes ?? [];
    if (!c || !live.overrides[c.id]) return stored;
    return stored.map((k) => {
      const t = liveOnly<number>(c.id, `kf.${k.id}.t`);
      const interp = liveOnly<Interp>(c.id, `kf.${k.id}.interp`);
      return t === undefined && !interp ? k : { ...k, t: t ?? k.t, ...(interp ? { interp } : {}) };
    });
  };
  const selected = (): Kf | undefined => {
    const path = prop()?.path;
    const ids = ui.selectedKeys.filter((s) => s.path === path && s.clip === clip()?.id).map((s) => s.id);
    return ids.length === 1 ? keyframes().find((k) => k.id === ids[0]) : undefined;
  };

  // Curves: one for scalars, x and y for vectors.
  const series = createMemo((): { name: string; values: number[] }[] => {
    const c = clip();
    const p = prop();
    const a = anim();
    if (!c || !p || !a) return [];
    const ts = Array.from({ length: SAMPLES + 1 }, (_, i) => (c.duration * i) / SAMPLES);
    if (p.vec) {
      const vs = ts.map((t) => evalV(a, t));
      return [
        { name: 'x', values: vs.map((v) => v.x) },
        { name: 'y', values: vs.map((v) => v.y) },
      ];
    }
    return [{ name: 'v', values: ts.map((t) => evalF(a, t)) }];
  });
  const range = createMemo(() => valueRange(series().flatMap((s) => s.values)));
  const xOf = (t: number): number => PAD + ((W - 2 * PAD) * t) / Math.max(1, clip()?.duration ?? 1);
  const yOf = (v: number): number => {
    const [lo, hi] = range();
    return H - PAD - ((H - 2 * PAD) * (v - lo)) / (hi - lo);
  };
  const pathOf = (values: number[]): string =>
    values.map((v, i) => `${i ? 'L' : 'M'} ${xOf(((clip()?.duration ?? 0) * i) / SAMPLES)} ${yOf(v)}`).join(' ');
  const kfY = (k: Kf, axis: 'x' | 'y' | 'v'): number =>
    typeof k.value === 'number' ? yOf(k.value) : yOf(axis === 'y' ? k.value.y : k.value.x);

  let svg!: SVGSVGElement;
  const dragKf = (k: Kf, e: PointerEvent): void => {
    const c = clip();
    const p = prop();
    if (!c || !p) return;
    e.preventDefault();
    e.stopPropagation();
    setUi('selectedKeys', [{ clip: c.id, path: p.path, id: k.id }]);
    const r = svg.getBoundingClientRect();
    const x0 = e.clientX;
    const t0 = k.t;
    let edit: LiveEdit | null = null;
    dragPointer(svg, e, {
      move: (ev) => {
        if (!edit && Math.abs(ev.clientX - x0) < 3) return;
        edit ??= beginLive(tr('Move keyframe'));
        const dt = ((ev.clientX - x0) / r.width) * (W / (W - 2 * PAD)) * c.duration;
        const t = Math.round(clamp(t0 + dt, 0, c.duration));
        edit.update([{ type: 'moveKeyframe', clip: c.id, path: p.path, keyframe: k.id, t }], {
          overrides: { [c.id]: { [`kf.${k.id}.t`]: t } },
        });
      },
      up: () => {
        if (edit) void edit.commit();
        else seek(c.start + k.t);
      },
      cancel: () => edit?.cancel(),
    });
  };

  const setInterp = (i: Interp): void => {
    const c = clip();
    const p = prop();
    const k = selected();
    if (c && p && k) void run({ type: 'setKeyframeInterp', clip: c.id, path: p.path, keyframe: k.id, interp: i });
  };
  const ease = gesture(
    () => t('Edit easing'),
    (_at, i: Interp) => {
      const c = clip();
      const p = prop();
      const k = selected();
      if (!c || !p || !k) return null;
      return {
        commands: [{ type: 'setKeyframeInterp', clip: c.id, path: p.path, keyframe: k.id, interp: i }],
        overrides: { [c.id]: { [`kf.${k.id}.interp`]: i } },
      };
    },
  );
  const interpOptions = [
    { value: 'linear', label: t('Linear') },
    { value: 'hold', label: t('Hold') },
    ...EASE_PRESETS.map((e) => ({ value: e.id, label: e.label })),
    { value: 'bezier', label: t('Custom curve') },
  ];

  return (
    <div class="kf-panel">
      <div class="kf-head">
        <span class="title">{t('Keyframes')}</span>
        <Show
          when={props().length}
          fallback={
            <span class="muted">{t('Select a clip with keyframes (◇ in the inspector) to edit its curves.')}</span>
          }
        >
          <Select
            aria-label={t('Property')}
            value={prop()?.path ?? ''}
            options={props().map((p) => ({ value: p.path, label: p.label }))}
            onChange={setPicked}
            width={180}
          />
          <Show when={selected()}>
            {(k) => (
              <>
                <span class="muted">{t('Easing to next')}</span>
                <Select
                  aria-label={t('Interpolation')}
                  value={interpKey(k().interp)}
                  options={interpOptions}
                  onChange={(v) => setInterp(interpFromKey(v, k().interp))}
                  width={150}
                />
              </>
            )}
          </Show>
        </Show>
        <button
          class="icon-btn close"
          aria-label={t('Close keyframe panel')}
          onClick={() => setUi('keyframePanel', false)}
        >
          <Icon name="X" size={14} />
        </button>
      </div>
      <div class="kf-body">
        <svg ref={svg} class="graph" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none">
          <For each={[0.25, 0.5, 0.75]}>
            {(g) => (
              <line x1={PAD} x2={W - PAD} y1={PAD + (H - 2 * PAD) * g} y2={PAD + (H - 2 * PAD) * g} class="grid" />
            )}
          </For>
          <For each={series()}>
            {(s) => <path d={pathOf(s.values)} class={`curve ${s.name}`} vector-effect="non-scaling-stroke" />}
          </For>
          <Show when={clip()}>
            {(c) => {
              const x = (): number => xOf(clamp(playhead() - c().start, 0, c().duration));
              return <line x1={x()} x2={x()} y1={0} y2={H} class="playhead" vector-effect="non-scaling-stroke" />;
            }}
          </Show>
          <For each={keyframes()}>
            {(k) => (
              <For each={prop()?.vec ? (['x', 'y'] as const) : (['v'] as const)}>
                {(axis) => (
                  <rect
                    x={xOf(k.t) - 5}
                    y={kfY(k, axis) - 5}
                    width={10}
                    height={10}
                    transform={`rotate(45 ${xOf(k.t)} ${kfY(k, axis)})`}
                    class={`kf ${selected()?.id === k.id ? 'on' : ''}`}
                    onPointerDown={(e) => dragKf(k, e)}
                  />
                )}
              </For>
            )}
          </For>
        </svg>
        <Show when={selected()?.interp?.type === 'bezier' ? selected()?.interp : undefined}>
          {(i) => (
            <BezierEditor
              interp={i() as Extract<Interp, { type: 'bezier' }>}
              onChange={ease.send}
              onStart={ease.start}
              onEnd={ease.end}
            />
          )}
        </Show>
      </div>
    </div>
  );
}
