// Panels for masks, track mattes, corner pin, shapes, sticker looks and the
// canvas behind a picture.
import { For, Index, Show, type JSX } from 'solid-js';
import { ColorPicker } from '../../components/ColorPicker';
import { Section, Select } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import { PropertyRow } from '../../components/PropertyRow';
import { run } from '../../core/actions';
import { SHAPES } from '../../core/clips';
import { cssOf } from '../../core/color';
import type {
  CanvasFill,
  Clip,
  Color,
  CornerPin,
  Fill,
  GradientStop,
  Mask,
  MaskShape,
  ShapeKind,
} from '../../core/ipc/model';
import { liveOnly, liveValue, type LiveStep } from '../../core/live';
import { maskIndex, maskPath, maskProps, masksOf, newMask, pen, pickMask, setPen } from '../../core/masks';
import { patchAll } from '../../core/path';
import { getPath, propStepAll, setPropAll } from '../../core/props';
import { clipsOf, project } from '../../core/store/project';
import { toast } from '../../core/store/ui';
import { t } from '../../core/i18n';
import { AnimRow, BoolRow, ColorRow, NumRow, SelectRow, StepRow, Vec2Row, gesture } from './rows';

const vis = 'kind.visual';
export const BLACK: Color = { r: 0, g: 0, b: 0, a: 1 };

// ---------------------------------------------------------------- masks

const MASKS: { id: MaskShape; icon: IconName; label: string }[] = [
  { id: 'linear', icon: 'Minus', label: t('Split') },
  { id: 'mirror', icon: 'Columns2', label: t('Mirror') },
  { id: 'circle', icon: 'Circle', label: t('Circle') },
  { id: 'rectangle', icon: 'Square', label: t('Rectangle') },
  { id: 'heart', icon: 'Heart', label: t('Heart') },
  { id: 'star', icon: 'Star', label: t('Star') },
  { id: 'path', icon: 'PenTool', label: t('Pen') },
];

export function MaskPanel(props: { clip: Clip }): JSX.Element {
  const list = (): Mask[] => masksOf(props.clip);
  const index = (): number => maskIndex(props.clip);
  const mask = (): Mask | undefined => list()[index()];
  const many = (): boolean => props.clip.kind.type === 'media';
  const p = (key: string): string => `${maskPath(index())}.${key}`;
  const save = (next: Mask[]): void =>
    void run({ type: 'setClipProps', id: props.clip.id, patch: patchAll(maskProps(props.clip, next)) }, true);
  const setShape = (shape: MaskShape): void => {
    if (shape === 'path') {
      setPen(props.clip.id);
      return;
    }
    setPen(null);
    const m = mask();
    // A drawn outline has another idea of size.
    const next = m && m.shape !== 'path' ? { ...m, shape } : { ...newMask(shape), invert: m?.invert ?? false };
    save(m ? list().map((x, i) => (i === index() ? next : x)) : [next]);
  };
  return (
    <div>
      <Show when={many() && list().length}>
        <div class="mask-list">
          <For each={list()}>
            {(m, i) => (
              <button class={`chip ${i() === index() ? 'on' : ''}`} onClick={() => pickMask(i())}>
                {`${i() + 1} ${MASKS.find((x) => x.id === m.shape)?.label ?? ''}`}
              </button>
            )}
          </For>
          <button
            class="icon-btn"
            title={t('Add mask')}
            aria-label={t('Add mask')}
            onClick={() => {
              const n = list().length;
              save([...list(), newMask('circle')]);
              pickMask(n);
            }}
          >
            <Icon name="Plus" size={14} />
          </button>
        </div>
      </Show>
      <div class="shape-grid">
        <button
          class={`shape ${mask() ? '' : 'active'}`}
          onClick={() => {
            setPen(null);
            save(list().filter((_, i) => i !== index()));
          }}
        >
          <Icon name="Ban" size={20} />
          <span>{t('None')}</span>
        </button>
        <For each={MASKS}>
          {(m) => (
            <button
              class={`shape ${(pen() ? 'path' : mask()?.shape) === m.id ? 'active' : ''}`}
              onClick={() => setShape(m.id)}
            >
              <Icon name={m.icon} size={20} />
              <span>{m.label}</span>
            </button>
          )}
        </For>
      </div>
      <Show when={pen()}>
        <div class="hint">
          {t(
            'Click in the player to set points, drag for curves. Click the first point or double-click to finish, Esc to cancel.',
          )}
        </div>
      </Show>
      <Show when={mask()}>
        {(m) => (
          <>
            <Show when={m().shape === 'path'}>
              <div class="hint">
                {t('Drag points in the player. Alt+drag bends a corner, double-click adds or removes a point.')}
              </div>
            </Show>
            <Show when={index() > 0}>
              <SelectRow
                clip={props.clip}
                path={p('mode')}
                label={t('With the masks before')}
                options={[
                  { value: 'add', label: t('Add') },
                  { value: 'subtract', label: t('Subtract') },
                  { value: 'intersect', label: t('Intersect') },
                ]}
              />
            </Show>
            <SelectRow
              clip={props.clip}
              path={p('target')}
              label={t('Applies to')}
              options={[
                { value: 'picture', label: t('The whole picture') },
                { value: 'effects', label: t('Effects only') },
                { value: 'color', label: t('Color only') },
              ]}
            />
            <Vec2Row clip={props.clip} path={p('center')} label={t('Position')} kx={100} ky={100} unit="%" />
            <Vec2Row
              clip={props.clip}
              path={p('size')}
              label={t('Size')}
              kx={100}
              ky={100}
              labels={['W', 'H']}
              unit="%"
              def={m().shape === 'path' ? { x: 1, y: 1 } : { x: 0.5, y: 0.5 }}
            />
            <AnimRow clip={props.clip} path={p('rotation')} label={t('Rotation')} min={-180} max={180} unit="°" />
            <AnimRow clip={props.clip} path={p('feather')} label={t('Feather')} min={0} max={100} />
            <NumBase clip={props.clip} path={p('expand')} label={t('Expand')} min={-100} max={100} unit="%" />
            <Show when={m().shape === 'rectangle'}>
              <AnimRow clip={props.clip} path={p('roundness')} label={t('Round corners')} min={0} max={100} />
            </Show>
            <BoolRow clip={props.clip} path={p('invert')} label={t('Invert')} />
          </>
        )}
      </Show>
    </div>
  );
}

/** An animatable that is missing from the document until it is first set. */
function NumBase(props: {
  clip: Clip;
  path: string;
  label: string;
  min: number;
  max: number;
  unit?: string;
}): JSX.Element {
  return (
    <Show
      when={getPath(props.clip, props.path)}
      fallback={
        <NumRow
          clip={props.clip}
          path={`${props.path}.base`}
          label={props.label}
          min={props.min}
          max={props.max}
          unit={props.unit ?? ''}
          def={0}
        />
      }
    >
      <AnimRow
        clip={props.clip}
        path={props.path}
        label={props.label}
        min={props.min}
        max={props.max}
        unit={props.unit ?? ''}
        def={0}
      />
    </Show>
  );
}

// ---------------------------------------------------------------- track matte, corner pin

export function MattePanel(props: { clip: Clip & { trackId?: string } }): JSX.Element {
  /** Whether something lies on the track right above. */
  const above = (): boolean => {
    const i = project.trackOrder.indexOf(props.clip.trackId ?? '');
    const id = project.trackOrder[i - 1];
    if (!id || project.tracks[id]?.kind === 'audio') return false;
    const end = props.clip.start + props.clip.duration;
    return clipsOf(id).some((c) => c.start < end && props.clip.start < c.start + c.duration);
  };
  return (
    <Section title={t('Track matte')} open={!!getPath(props.clip, `${vis}.matte`)}>
      <PropertyRow label={t('Show through')} inline>
        <Select
          value={(getPath(props.clip, `${vis}.matte`) as string | undefined) ?? 'none'}
          options={[
            { value: 'none', label: t('Off') },
            { value: 'alpha', label: t('The shape above') },
            { value: 'alphaInverted', label: t('Around the shape above') },
            { value: 'luma', label: t('Bright parts above') },
            { value: 'lumaInverted', label: t('Dark parts above') },
          ]}
          onChange={(v) => void setPropAll(props.clip, `${vis}.matte`, v === 'none' ? null : v)}
        />
      </PropertyRow>
      <Show when={getPath(props.clip, `${vis}.matte`) && !above()}>
        <div class="hint">{t('Put a text, shape or picture on the track right above this clip.')}</div>
      </Show>
    </Section>
  );
}

export function CornerPinPanel(props: { clip: Clip }): JSX.Element {
  const path = `${vis}.cornerPin`;
  const zero = (): { base: { x: number; y: number } } => ({ base: { x: 0, y: 0 } });
  const corners: [keyof CornerPin, string][] = [
    ['tl', t('Top left')],
    ['tr', t('Top right')],
    ['bl', t('Bottom left')],
    ['br', t('Bottom right')],
  ];
  return (
    <Section
      title={t('Corner pin')}
      enabled={!!getPath(props.clip, path)}
      open={!!getPath(props.clip, path)}
      onToggle={(on) =>
        void setPropAll(props.clip, path, on ? { tl: zero(), tr: zero(), bl: zero(), br: zero() } : null)
      }
    >
      <Show
        when={getPath(props.clip, path)}
        fallback={<div class="hint">{t('Pull the four corners apart, for example to put a video on a screen.')}</div>}
      >
        <For each={corners}>
          {([id, label]) => (
            <Vec2Row clip={props.clip} path={`${path}.${id}`} label={label} kx={100} ky={100} unit="%" />
          )}
        </For>
      </Show>
    </Section>
  );
}

// ---------------------------------------------------------------- canvas

const projectStep = (background: CanvasFill): LiveStep | null => {
  const cur = project.settings;
  return cur
    ? {
        commands: [{ type: 'setProjectSettings', settings: { ...cur, background } }],
        overrides: { project: { background } },
      }
    : null;
};

/** What shows beside the picture: for the whole project, or for this clip only. */
export function CanvasPanel(props: { clip?: Clip }): JSX.Element {
  const path = `${vis}.canvasFill`;
  const own = (): CanvasFill | undefined => (props.clip ? liveValue<CanvasFill>(props.clip, path) : undefined);
  const shared = (): CanvasFill =>
    liveOnly<CanvasFill>('project', 'background') ?? project.settings?.background ?? { type: 'color', color: BLACK };
  const fill = (): CanvasFill => own() ?? shared();
  const step = (f: CanvasFill): LiveStep | null =>
    props.clip && own() ? propStepAll(props.clip, path, f) : projectStep(f);
  const set = (f: CanvasFill): void => {
    const s = step(f);
    const c = s?.commands[0];
    if (c) void run(c, true);
  };
  const images = (): { value: string; label: string }[] =>
    project.mediaOrder.flatMap((id) => {
      const m = project.media[id];
      return m?.kind === 'image' ? [{ value: id, label: m.name }] : [];
    });
  const pick = (type: string): void => {
    if (type === 'blur') return set({ type, amount: 2 });
    if (type === 'color') return set({ type, color: BLACK });
    if (type === 'gradient')
      return set({ type, from: { r: 0.1, g: 0.6, b: 0.65, a: 1 }, to: { r: 0.3, g: 0.15, b: 0.6, a: 1 }, angle: 90 });
    const first = images()[0];
    if (first) set({ type: 'image', media: first.value });
    else toast(t('Import a picture first, then choose it here'));
  };
  const g = gesture(
    () => t('Canvas'),
    (_at, f: CanvasFill) => step(f),
  );
  return (
    <Section title={t('Canvas')} open={!!own()}>
      <Show when={props.clip}>
        {(c) => (
          <PropertyRow label={t('For')} inline>
            <Select
              value={own() ? 'clip' : 'all'}
              options={[
                { value: 'all', label: t('All clips') },
                { value: 'clip', label: t('This clip only') },
              ]}
              onChange={(v) => void setPropAll(c(), path, v === 'clip' ? { ...shared() } : null)}
            />
          </PropertyRow>
        )}
      </Show>
      <PropertyRow label={t('Background')} inline>
        <Select
          value={fill().type}
          options={[
            { value: 'color', label: t('Color') },
            { value: 'blur', label: t('Blur') },
            { value: 'gradient', label: t('Gradient') },
            { value: 'image', label: t('Picture') },
          ]}
          onChange={pick}
        />
      </PropertyRow>
      <Show when={((f) => f.type === 'color' && f)(fill())}>
        {(f) => (
          <ColorLine
            label={t('Color')}
            value={f().color}
            onInput={(color) => g.send({ type: 'color', color })}
            onStart={g.start}
            onEnd={g.end}
          />
        )}
      </Show>
      <Show when={((f) => f.type === 'blur' && f)(fill())}>
        {(f) => (
          <StepRow
            label={t('Blur level')}
            value={f().amount}
            min={1}
            max={4}
            step={0.5}
            decimals={1}
            onStep={(amount) => step({ type: 'blur', amount })}
          />
        )}
      </Show>
      <Show when={((f) => f.type === 'gradient' && f)(fill())}>
        {(f) => (
          <>
            <ColorLine
              label={t('From')}
              value={f().from}
              onInput={(from) => g.send({ ...f(), from })}
              onStart={g.start}
              onEnd={g.end}
            />
            <ColorLine
              label={t('To')}
              value={f().to}
              onInput={(to) => g.send({ ...f(), to })}
              onStart={g.start}
              onEnd={g.end}
            />
            <StepRow
              label={t('Angle')}
              value={f().angle}
              min={0}
              max={360}
              unit="°"
              onStep={(angle) => step({ ...f(), angle })}
            />
          </>
        )}
      </Show>
      <Show when={((f) => f.type === 'image' && f)(fill())}>
        {(f) => (
          <PropertyRow label={t('Picture')} inline>
            <Select value={f().media} options={images()} onChange={(media) => set({ type: 'image', media })} />
          </PropertyRow>
        )}
      </Show>
    </Section>
  );
}

export function ColorLine(props: {
  label: string;
  value: Color;
  onInput: (c: Color) => void;
  onStart: () => void;
  onEnd: () => void;
}): JSX.Element {
  return (
    <PropertyRow label={props.label} inline>
      <ColorPicker
        value={props.value}
        label={props.label}
        alpha
        onInput={(c) => props.onInput(c)}
        onStart={() => props.onStart()}
        onEnd={() => props.onEnd()}
      />
    </PropertyRow>
  );
}

// ---------------------------------------------------------------- shapes

const SHAPE_ICONS: Partial<Record<string, IconName>> = {
  rectangle: 'Square',
  rounded: 'Square',
  ellipse: 'Circle',
  triangle: 'Triangle',
  hexagon: 'Hexagon',
  star: 'Star',
  heart: 'Heart',
  line: 'Minus',
  arrow: 'MoveRight',
};

export function ShapePanel(props: { clip: Clip }): JSX.Element {
  const shape = (): ShapeKind => (getPath(props.clip, 'kind.shape') as ShapeKind | undefined) ?? 'rectangle';
  const fill = (): Fill | null => liveValue<Fill | null>(props.clip, 'kind.fill') ?? null;
  const canvas = (): boolean => shape() === 'background';
  const kinds = SHAPES.filter((s) => s.shape !== 'background' && s.id !== 'rounded');
  const setFill = (f: Fill | null): void => void setPropAll(props.clip, 'kind.fill', f);
  const g = gesture(
    () => t('Fill'),
    (_at, f: Fill) => propStepAll(props.clip, 'kind.fill', f),
  );
  const first = (f: Fill | null): Color => (f?.type === 'solid' ? f.color : (f?.stops[0]?.color ?? BLACK));
  return (
    <>
      <Show when={!canvas()}>
        <div class="shape-grid">
          <For each={kinds}>
            {(s) => (
              <button
                class={`shape ${shape() === s.shape ? 'active' : ''}`}
                onClick={() => void setPropAll(props.clip, 'kind.shape', s.shape)}
              >
                <Icon name={SHAPE_ICONS[s.id] ?? 'Square'} size={20} />
                <span>{s.name}</span>
              </button>
            )}
          </For>
        </div>
      </Show>
      <Section
        title={t('Fill')}
        enabled={!!fill()}
        onToggle={(on) => setFill(on ? { type: 'solid', color: { r: 1, g: 1, b: 1, a: 1 } } : null)}
      >
        <PropertyRow label={t('Kind')} inline>
          <Select
            value={fill()?.type ?? 'solid'}
            options={[
              { value: 'solid', label: t('One color') },
              { value: 'gradient', label: t('Gradient') },
            ]}
            onChange={(v) =>
              setFill(
                v === 'solid'
                  ? { type: 'solid', color: first(fill()) }
                  : {
                      type: 'gradient',
                      stops: [
                        { pos: 0, color: first(fill()) },
                        { pos: 1, color: { r: 0.42, g: 0.2, b: 0.85, a: 1 } },
                      ],
                      angle: 90,
                      radial: false,
                    },
              )
            }
          />
        </PropertyRow>
        <Show when={((f) => f?.type === 'solid' && f)(fill())}>
          {(f) => (
            <ColorLine
              label={t('Color')}
              value={f().color}
              onInput={(color) => g.send({ type: 'solid', color })}
              onStart={g.start}
              onEnd={g.end}
            />
          )}
        </Show>
        <Show when={((f) => f?.type === 'gradient' && f)(fill())}>
          {(f) => (
            <>
              <div
                class="grad-bar"
                style={{
                  background: `linear-gradient(90deg, ${f()
                    .stops.map((s) => `${cssOf(s.color)} ${s.pos * 100}%`)
                    .join(', ')})`,
                }}
              />
              <Index each={f().stops}>
                {(s, i) => {
                  const put = (x: Partial<GradientStop>): void =>
                    g.send({ ...f(), stops: f().stops.map((o, j) => (j === i ? { ...o, ...x } : o)) });
                  return (
                    <ColorLine
                      label={t('Color {i}', { i: i + 1 })}
                      value={s().color}
                      onInput={(color) => put({ color })}
                      onStart={g.start}
                      onEnd={g.end}
                    />
                  );
                }}
              </Index>
              <div class="align-row">
                <button
                  class="btn small"
                  disabled={f().stops.length >= 5}
                  onClick={() => {
                    const stops = [...f().stops, { pos: 1, color: first(f()) }];
                    const n = stops.length - 1;
                    setFill({ ...f(), stops: stops.map((o, j) => ({ ...o, pos: j / n })) });
                  }}
                >
                  {t('Add color')}
                </button>
                <button
                  class="btn small"
                  disabled={f().stops.length <= 2}
                  onClick={() => {
                    const stops = f().stops.slice(0, -1);
                    setFill({ ...f(), stops: stops.map((o, j) => ({ ...o, pos: j / (stops.length - 1) })) });
                  }}
                >
                  {t('Remove color')}
                </button>
              </div>
              <PropertyRow label={t('Direction')} inline>
                <Select
                  value={f().radial ? 'radial' : 'linear'}
                  options={[
                    { value: 'linear', label: t('Straight') },
                    { value: 'radial', label: t('From the middle') },
                  ]}
                  onChange={(v) => setFill({ ...f(), radial: v === 'radial' })}
                />
              </PropertyRow>
              <Show when={!f().radial}>
                <StepRow
                  label={t('Angle')}
                  value={f().angle}
                  min={0}
                  max={360}
                  unit="°"
                  onStep={(angle) => propStepAll(props.clip, 'kind.fill', { ...f(), angle })}
                />
              </Show>
            </>
          )}
        </Show>
      </Section>
      <Show when={!canvas()}>
        <Toggled
          clip={props.clip}
          title={t('Outline')}
          path="kind.stroke"
          on={{ enabled: true, color: BLACK, width: 8 }}
          flag
        >
          <ColorRow clip={props.clip} path="kind.stroke.color" label={t('Color')} alpha />
          <NumRow clip={props.clip} path="kind.stroke.width" label={t('Width')} min={0} max={100} def={8} />
        </Toggled>
        <Section title={t('Shape')}>
          <NumRow clip={props.clip} path="kind.size.x" label={t('Width')} min={4} max={2000} def={320} />
          <NumRow clip={props.clip} path="kind.size.y" label={t('Height')} min={4} max={2000} def={320} />
          <Show when={['rectangle', 'triangle', 'polygon', 'star'].includes(shape())}>
            <NumRow
              clip={props.clip}
              path="kind.corner"
              label={t('Round corners')}
              min={0}
              max={100}
              k={100}
              unit="%"
              def={0}
            />
          </Show>
          <Show when={shape() === 'polygon' || shape() === 'star'}>
            <NumRow clip={props.clip} path="kind.points" label={t('Points')} min={3} max={24} step={1} def={5} />
          </Show>
          <Show when={shape() === 'star'}>
            <NumRow
              clip={props.clip}
              path="kind.inner"
              label={t('Depth')}
              min={5}
              max={95}
              k={100}
              unit="%"
              def={0.5}
            />
          </Show>
        </Section>
        <ShadowSection clip={props.clip} path="kind.shadow" />
      </Show>
    </>
  );
}

/** A part of the look that is off until it is switched on. */
function Toggled(props: {
  clip: Clip;
  title: string;
  path: string;
  on: Record<string, unknown>;
  /** Off means `enabled: false`, not absent. */
  flag?: boolean;
  children: JSX.Element;
}): JSX.Element {
  const value = (): { enabled?: boolean } | undefined =>
    getPath(props.clip, props.path) as { enabled?: boolean } | undefined;
  const active = (): boolean => !!value() && value()?.enabled !== false;
  return (
    <Section
      title={props.title}
      enabled={active()}
      open={active()}
      onToggle={(v) => {
        if (v)
          void setPropAll(props.clip, props.path, value() && props.flag ? { ...value(), enabled: true } : props.on);
        else if (props.flag) void setPropAll(props.clip, `${props.path}.enabled`, false);
        else void setPropAll(props.clip, props.path, null);
      }}
    >
      <Show when={active()}>{props.children}</Show>
    </Section>
  );
}

export function ShadowSection(props: { clip: Clip; path: string }): JSX.Element {
  return (
    <Toggled
      clip={props.clip}
      title={t('Shadow')}
      path={props.path}
      on={{ enabled: true, color: BLACK, opacity: 0.6, blur: 12, distance: 10, angle: -45 }}
    >
      <ColorRow clip={props.clip} path={`${props.path}.color`} label={t('Color')} />
      <NumRow
        clip={props.clip}
        path={`${props.path}.opacity`}
        label={t('Opacity')}
        min={0}
        max={100}
        k={100}
        def={0.6}
      />
      <NumRow clip={props.clip} path={`${props.path}.blur`} label={t('Blur')} min={0} max={100} def={12} />
      <NumRow clip={props.clip} path={`${props.path}.distance`} label={t('Distance')} min={0} max={100} def={10} />
      <NumRow
        clip={props.clip}
        path={`${props.path}.angle`}
        label={t('Angle')}
        min={-180}
        max={180}
        unit="°"
        def={-45}
      />
    </Toggled>
  );
}

// ---------------------------------------------------------------- stickers

export function StickerLook(props: { clip: Clip }): JSX.Element {
  return (
    <>
      <Toggled
        clip={props.clip}
        title={t('Tint')}
        path="kind.tint"
        on={{ color: { r: 0, g: 0.6, b: 0.65, a: 1 }, amount: 1 }}
      >
        <ColorRow clip={props.clip} path="kind.tint.color" label={t('Color')} />
        <NumRow
          clip={props.clip}
          path="kind.tint.amount"
          label={t('Amount')}
          min={0}
          max={100}
          k={100}
          unit="%"
          def={1}
        />
      </Toggled>
      <Toggled
        clip={props.clip}
        title={t('Outline')}
        path="kind.outline"
        on={{ enabled: true, color: { r: 1, g: 1, b: 1, a: 1 }, width: 8 }}
      >
        <ColorRow clip={props.clip} path="kind.outline.color" label={t('Color')} alpha />
        <NumRow clip={props.clip} path="kind.outline.width" label={t('Width')} min={0} max={60} def={8} />
      </Toggled>
      <ShadowSection clip={props.clip} path="kind.shadow" />
    </>
  );
}
