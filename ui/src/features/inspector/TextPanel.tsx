// Text and caption inspector. The text field is a second view of the session
// the canvas editor uses; letter styles act on the selected letters, if any.
import { For, Index, Show, createEffect, createMemo, onCleanup, type JSX } from 'solid-js';
import { ColorPicker } from '../../components/ColorPicker';
import { Section, Select, Tabs } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import { NumberField } from '../../components/NumberField';
import { PropertyRow } from '../../components/PropertyRow';
import { Slider } from '../../components/Slider';
import { run } from '../../core/actions';
import { catalog, type TextPreset } from '../../core/catalog';
import { cssOf, hexOf } from '../../core/color';
import type { Clip, Color, GradientStop, SpanStyle, TextStyle } from '../../core/ipc/model';
import { beginLive, liveObject, liveValue, mergeSteps, type LiveEdit } from '../../core/live';
import { patchAll } from '../../core/path';
import { getPath, mixed, propStep, propStepAll, setPropAll, targets } from '../../core/props';
import { clipsOf, project } from '../../core/store/project';
import { setUi, toast, ui } from '../../core/store/ui';
import {
  applyStep,
  closeText,
  contentOf,
  hasLetters,
  isTextClip,
  letterStepAll,
  letterValue,
  lookOf,
  openText,
  styleOf,
  textSession,
  toggleLetters,
  type SpanToggle,
} from '../../core/textSession';
import { FontPicker } from './FontPicker';
import { BlendPanel, EffectStack, MotionBlurPanel, TransformPanel } from './panels';
import { ColorRow, NumRow, SelectRow, gesture } from './rows';
import { t } from '../../core/i18n';
import './text.css';

const ST = 'kind.style';

function ContentField(props: { clip: Clip }): JSX.Element {
  let el!: HTMLTextAreaElement;
  const mine = () => {
    const s = textSession();
    return s?.clip === props.clip.id ? s : null;
  };
  /** Input, with the session opened if a click elsewhere had closed it. */
  const session = () => {
    if (!mine()) openText(props.clip.id, { at: el.selectionStart });
    return mine();
  };
  createEffect(() => {
    const v = contentOf(props.clip);
    if (el.value !== v && !mine()?.composing()) el.value = v;
  });
  const type = (): void => {
    const back = el.selectionDirection === 'backward';
    const [a, b] = [el.selectionStart, el.selectionEnd];
    session()?.type(el.value, back ? b : a, back ? a : b);
  };
  const pull = (): void => {
    const s = mine();
    if (s && !s.canvas() && !s.composing()) s.select(el.selectionStart, el.selectionEnd);
  };
  return (
    <textarea
      ref={el}
      class="textedit"
      dir="auto"
      placeholder={t('Enter text')}
      aria-label={t('Text')}
      spellcheck={false}
      rows={3}
      onFocus={() => {
        session()?.setCanvas(false);
      }}
      onBlur={() => mine()?.flush()}
      onCompositionStart={() => session()?.setComposing(true)}
      onCompositionEnd={() => {
        mine()?.setComposing(false);
        type();
      }}
      onPaste={() => mine()?.flush()}
      onPointerUp={() => setTimeout(pull, 0)}
      onKeyUp={pull}
      onKeyDown={(e) => {
        // 229: WebKit reports the key that ends a composition after it ended.
        // eslint-disable-next-line @typescript-eslint/no-deprecated
        if (e.isComposing || e.keyCode === 229) return e.stopPropagation();
        const k = e.ctrlKey && !e.altKey && !e.shiftKey ? e.code : '';
        const letter = k === 'KeyB' ? 'bold' : k === 'KeyI' ? 'italic' : k === 'KeyU' ? 'underline' : null;
        if (letter) {
          e.preventDefault();
          pull();
          toggleLetters(props.clip, letter);
        } else if (e.key === 'Escape' || (e.key === 'Enter' && e.ctrlKey)) {
          e.preventDefault();
          closeText();
          el.blur();
        } else if (e.ctrlKey && ['KeyZ', 'KeyY', 'KeyS', 'KeyE'].includes(e.code)) return;
        e.stopPropagation();
      }}
      onInput={type}
    />
  );
}

/** Colour of the selected letters. */
function LetterColor(props: { clip: Clip; field: 'color' | 'background'; label: string }): JSX.Element {
  const g = gesture(
    () => props.label,
    (_at, c: Color) => letterStepAll(props.clip, props.field, c),
  );
  const value = () => letterValue(props.clip, props.field);
  return (
    <PropertyRow label={props.label} inline>
      <ColorPicker
        value={value() ?? { r: 1, g: 1, b: 1, a: 1 }}
        mixed={value() === undefined || (!hasLetters(props.clip) && mixed(props.clip, `${ST}.color`))}
        alpha
        label={props.label}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
    </PropertyRow>
  );
}

/** Font size; of selected letters it is their share of the text's size. */
function SizeRow(props: { clip: Clip }): JSX.Element {
  const base = (): number => liveValue<number>(props.clip, `${ST}.fontSize`) ?? 72;
  const letters = (): boolean => hasLetters(props.clip);
  const scale = (): number | undefined => letterValue(props.clip, 'fontScale');
  const shown = (): number => Math.round(base() * (letters() ? (scale() ?? 1) : 1));
  const g = gesture(
    () => t('Font size'),
    (_at, v: number, delta?: number) =>
      letters()
        ? letterStepAll(props.clip, 'fontScale', Math.max(0.1, Math.min(5, v / base())))
        : propStepAll(props.clip, `${ST}.fontSize`, v, delta),
  );
  const step = (d: number): void => g.send(Math.max(8, Math.min(600, shown() + d)));
  return (
    <PropertyRow label={t('Font size')}>
      <Slider
        value={shown()}
        min={8}
        max={400}
        step={1}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
        aria-label={t('Font size')}
      />
      <button class="icon-btn" aria-label={t('Smaller')} onClick={(e) => step(e.shiftKey ? -10 : -1)}>
        <Icon name="Minus" size={13} />
      </button>
      <NumberField
        value={shown()}
        min={8}
        max={600}
        mixed={letters() ? scale() === undefined : mixed(props.clip, `${ST}.fontSize`)}
        onInput={g.send}
        onStart={g.start}
        onEnd={g.end}
      />
      <button class="icon-btn" aria-label={t('Larger')} onClick={(e) => step(e.shiftKey ? 10 : 1)}>
        <Icon name="Plus" size={13} />
      </button>
    </PropertyRow>
  );
}

const TOGGLES: [SpanToggle, IconName, string][] = [
  ['bold', 'Bold', t('Bold (Ctrl+B while editing)')],
  ['italic', 'Italic', t('Italic (Ctrl+I while editing)')],
  ['underline', 'Underline', t('Underline (Ctrl+U while editing)')],
  ['strikethrough', 'Strikethrough', t('Strikethrough')],
];

const H = ['left', 'center', 'right'] as const;
const V = ['top', 'middle', 'bottom'] as const;

function AlignRow(props: { clip: Clip }): JSX.Element {
  const st = (): TextStyle => styleOf(props.clip);
  const icons = { left: 'AlignLeft', center: 'AlignCenter', right: 'AlignRight' } as const;
  const vicons = {
    top: 'AlignVerticalJustifyStart',
    middle: 'AlignVerticalJustifyCenter',
    bottom: 'AlignVerticalJustifyEnd',
  } as const;
  return (
    <PropertyRow label={t('Alignment')} inline>
      <div class="btn-row">
        <For each={H}>
          {(h) => (
            <button
              class={`icon-btn ${st().align === h ? 'active' : ''}`}
              aria-label={t('Align {h}', { h })}
              title={t('Align {h}', { h })}
              onClick={() => void setPropAll(props.clip, `${ST}.align`, h)}
            >
              <Icon name={icons[h]} size={14} />
            </button>
          )}
        </For>
        <Show when={st().boxHeight !== null}>
          <span class="gap" />
          <For each={V}>
            {(v) => (
              <button
                class={`icon-btn ${st().valign === v ? 'active' : ''}`}
                aria-label={t('Align {v}', { v })}
                title={t('Align {v}', { v })}
                onClick={() => void setPropAll(props.clip, `${ST}.valign`, v)}
              >
                <Icon name={vicons[v]} size={14} />
              </button>
            )}
          </For>
        </Show>
      </div>
    </PropertyRow>
  );
}

/** A size that can be automatic (`null`) or a share of the canvas. */
function BoxRow(props: { clip: Clip; field: 'wrapWidth' | 'boxHeight'; label: string; def: number }): JSX.Element {
  const path = (): string => `${ST}.${props.field}`;
  const v = (): number | null => liveValue<number | null>(props.clip, path()) ?? null;
  const g = gesture(
    () => props.label,
    (_at, n: number, delta?: number) =>
      propStepAll(props.clip, path(), n / 100, delta === undefined ? undefined : delta / 100),
  );
  return (
    <PropertyRow label={props.label} inline={v() === null}>
      <Select
        value={v() === null ? 'auto' : 'fixed'}
        options={[
          { value: 'auto', label: t('Auto') },
          { value: 'fixed', label: t('Fixed') },
        ]}
        onChange={(m) => void setPropAll(props.clip, path(), m === 'auto' ? null : props.def)}
      />
      <Show when={v() !== null}>
        <Slider
          value={(v() ?? props.def) * 100}
          min={5}
          max={100}
          step={1}
          onInput={g.send}
          onStart={g.start}
          onEnd={g.end}
          aria-label={props.label}
        />
        <NumberField
          value={Math.round((v() ?? props.def) * 100)}
          min={5}
          max={200}
          unit="%"
          onInput={g.send}
          onStart={g.start}
          onEnd={g.end}
        />
      </Show>
    </PropertyRow>
  );
}

function GradientSection(props: { clip: Clip }): JSX.Element {
  const st = (): TextStyle => styleOf(props.clip);
  /** Older texts store a second colour instead of stops. */
  const stops = createMemo((): GradientStop[] => {
    const s = st();
    if (s.gradientStops.length) return s.gradientStops;
    return s.gradient
      ? [
          { pos: 0, color: s.color },
          { pos: 1, color: s.gradient },
        ]
      : [];
  });
  const set = (list: GradientStop[]): void => {
    applyStep(t('Gradient'), step(list));
  };
  const step = (list: GradientStop[]) =>
    mergeSteps(
      ...targets(props.clip, ST).map((c) => {
        const values = { [`${ST}.gradientStops`]: list, [`${ST}.gradient`]: null };
        return {
          commands: [{ type: 'setClipProps' as const, id: c.id, patch: patchAll(values) }],
          overrides: { [c.id]: values },
        };
      }),
    );
  const g = gesture(
    () => t('Gradient'),
    (_at, i: number, s: Partial<GradientStop>) => step(stops().map((x, j) => (j === i ? { ...x, ...s } : x))),
  );
  return (
    <Section
      title={t('Gradient')}
      enabled={stops().length > 0}
      open={stops().length > 0}
      onToggle={(on) =>
        set(
          on
            ? [
                { pos: 0, color: st().color },
                { pos: 1, color: { r: 0, g: 0.78, b: 0.75, a: 1 } },
              ]
            : [],
        )
      }
    >
      <Show
        when={stops().length}
        fallback={<div class="hint">{t('Turn it on to fill the letters with several colours.')}</div>}
      >
        <Index each={stops()}>
          {(s, i) => (
            <PropertyRow label={t('Colour {i}', { i: i + 1 })} inline>
              <ColorPicker
                value={s().color}
                alpha
                label={t('Gradient colour {i}', { i: i + 1 })}
                onInput={(color) => g.send(i, { color })}
                onStart={g.start}
                onEnd={g.end}
              />
              <NumberField
                value={Math.round(s().pos * 100)}
                min={0}
                max={100}
                unit="%"
                width={64}
                onInput={(v) => g.send(i, { pos: v / 100 })}
                onStart={g.start}
                onEnd={g.end}
              />
              <button
                class="icon-btn"
                aria-label={t('Remove colour')}
                disabled={stops().length <= 2}
                onClick={() => set(stops().filter((_, j) => j !== i))}
              >
                <Icon name="X" size={12} />
              </button>
            </PropertyRow>
          )}
        </Index>
        <div class="btn-row pad">
          <button
            class="btn small"
            disabled={stops().length >= 5}
            onClick={() => {
              const l = stops();
              const last = l[l.length - 1];
              const prev = l[l.length - 2];
              if (last && prev)
                set([...l.slice(0, -1), { pos: (last.pos + prev.pos) / 2, color: { ...last.color } }, last]);
            }}
          >
            {t('Add colour')}
          </button>
          <button
            class="btn small"
            onClick={() =>
              set(
                stops()
                  .map((s) => ({ ...s, pos: 1 - s.pos }))
                  .reverse(),
              )
            }
          >
            {t('Reverse')}
          </button>
        </div>
        <NumRow clip={props.clip} path={`${ST}.gradientAngle`} label={t('Angle')} min={0} max={360} unit="°" def={90} />
      </Show>
    </Section>
  );
}

/** Letters as the engine would colour them, in CSS. */
export function lookCss(s: TextStyle): JSX.CSSProperties {
  const grad = s.gradientStops.length
    ? s.gradientStops.map((g) => `${cssOf(g.color)} ${g.pos * 100}%`).join(', ')
    : s.gradient
      ? `${cssOf(s.color)}, ${cssOf(s.gradient)}`
      : null;
  const shadow = [
    ...(s.shadow.enabled ? [`1px 2px 2px ${cssOf({ ...s.shadow.color, a: s.shadow.opacity })}`] : []),
    ...(s.glow.enabled ? [`0 0 8px ${hexOf(s.glow.color)}`] : []),
  ];
  return {
    color: grad ? 'transparent' : cssOf(s.color),
    'font-weight': s.bold ? 800 : 500,
    'font-style': s.italic ? 'italic' : 'normal',
    ...(grad
      ? {
          'background-image': `linear-gradient(${s.gradientAngle + 90}deg, ${grad})`,
          '-webkit-background-clip': 'text',
        }
      : s.background.enabled
        ? {
            'background-color': cssOf({ ...s.background.color, a: s.background.opacity }),
            'border-radius': '4px',
            padding: '0 6px',
          }
        : {}),
    ...(s.stroke.enabled
      ? {
          '-webkit-text-stroke': `${Math.max(1, s.stroke.width / 5)}px ${hexOf(s.stroke.color)}`,
          'paint-order': 'stroke fill',
        }
      : {}),
    ...(shadow.length ? { 'text-shadow': shadow.join(', ') } : {}),
  };
}

/** Puts a style preset on the selected texts; `all` also takes font, size and layout. */
export function applyPreset(clip: Clip, preset: TextPreset, all: boolean): void {
  applyStep(
    t('Text style'),
    mergeSteps(
      ...targets(clip, ST).map((c) => {
        const from = preset.style;
        const style = {
          ...(all ? { ...from, wrapWidth: styleOf(c).wrapWidth } : lookOf(styleOf(c), from)),
          presetId: preset.id,
        };
        return propStep(c, ST, style);
      }),
    ),
  );
}

export function PresetGrid(props: { clip: Clip }): JSX.Element {
  return (
    <div class="preset-grid">
      <For each={catalog.textPresets}>
        {(p) => (
          <button
            class={`preset ${styleOf(props.clip).presetId === p.id ? 'active' : ''}`}
            title={t('{name} — Alt+click also takes its font, size and layout', { name: p.name })}
            aria-label={p.name}
            onClick={(e) => applyPreset(props.clip, p, e.altKey)}
          >
            <span style={lookCss(p.style)}>{t('Aa')}</span>
          </button>
        )}
      </For>
    </div>
  );
}

function BubblePanel(props: { clip: Clip }): JSX.Element {
  const cur = (): string | null => liveValue<string | null>(props.clip, 'kind.bubble') ?? null;
  return (
    <>
      <div class="shape-grid">
        <button
          class={`shape ${cur() ? '' : 'active'}`}
          onClick={() => void setPropAll(props.clip, 'kind.bubble', null)}
        >
          <Icon name="Ban" size={18} />
          <span>{t('None')}</span>
        </button>
        <For each={catalog.bubbles}>
          {(b) => (
            <button
              class={`shape ${cur() === b.id ? 'active' : ''}`}
              onClick={() => void setPropAll(props.clip, 'kind.bubble', b.id)}
            >
              <span class={`bubble-icon ${b.id}`} />
              <span>{b.name}</span>
            </button>
          )}
        </For>
      </div>
      <Show when={cur()}>
        <ColorRow clip={props.clip} path="kind.bubbleStyle.fill" label={t('Fill')} alpha />
        <ColorRow clip={props.clip} path="kind.bubbleStyle.stroke" label={t('Outline')} alpha />
        <NumRow
          clip={props.clip}
          path="kind.bubbleStyle.strokeWidth"
          label={t('Outline width')}
          min={0}
          max={40}
          def={4}
        />
        <NumRow clip={props.clip} path="kind.bubbleStyle.padding" label={t('Padding')} min={0} max={160} def={28} />
      </Show>
    </>
  );
}

const HIGHLIGHT = {
  color: { r: 1, g: 0.84, b: 0.04, a: 1 },
  background: { r: 0.04, g: 0.52, b: 1, a: 1 },
  mode: 'karaoke' as const,
};

function WordHighlight(props: { clip: Clip }): JSX.Element {
  const on = (): boolean => !!getPath(props.clip, 'kind.highlight');
  return (
    <Section
      title={t('Word highlight')}
      enabled={on()}
      open={on()}
      onToggle={(v) => void setPropAll(props.clip, 'kind.highlight', v ? HIGHLIGHT : null)}
    >
      <Show when={on()} fallback={<div class="hint">{t('Marks each word while it is spoken.')}</div>}>
        <SelectRow
          clip={props.clip}
          path="kind.highlight.mode"
          label={t('Mode')}
          options={[
            { value: 'karaoke', label: t('Karaoke') },
            { value: 'pop', label: t('Pop') },
            { value: 'box', label: t('Box') },
          ]}
        />
        <ColorRow clip={props.clip} path="kind.highlight.color" label={t('Word colour')} />
        <Show when={getPath(props.clip, 'kind.highlight.mode') === 'box'}>
          <ColorRow clip={props.clip} path="kind.highlight.background" label={t('Box colour')} alpha />
        </Show>
      </Show>
    </Section>
  );
}

function EffectSections(props: { clip: Clip }): JSX.Element {
  const on = (k: string): boolean => !!getPath(props.clip, `${ST}.${k}.enabled`);
  const toggle = (k: string) => (v: boolean) => void setPropAll(props.clip, `${ST}.${k}.enabled`, v);
  const num = (path: string, label: string, min: number, max: number, k = 1, unit = ''): JSX.Element => (
    <NumRow clip={props.clip} path={`${ST}.${path}`} label={label} min={min} max={max} k={k} unit={unit} />
  );
  return (
    <>
      <Section title={t('Stroke')} enabled={on('stroke')} open={on('stroke')} onToggle={toggle('stroke')}>
        <ColorRow clip={props.clip} path={`${ST}.stroke.color`} label={t('Color')} />
        {num('stroke.width', t('Width'), 0, 40)}
      </Section>
      <Section title={t('Outer stroke')} enabled={on('stroke2')} open={on('stroke2')} onToggle={toggle('stroke2')}>
        <ColorRow clip={props.clip} path={`${ST}.stroke2.color`} label={t('Color')} />
        {num('stroke2.width', t('Width'), 0, 60)}
      </Section>
      <Section
        title={t('Background')}
        enabled={on('background')}
        open={on('background')}
        onToggle={toggle('background')}
      >
        <ColorRow clip={props.clip} path={`${ST}.background.color`} label={t('Color')} />
        {num('background.opacity', t('Opacity'), 0, 100, 100, '%')}
        {num('background.roundness', t('Roundness'), 0, 100, 100, '%')}
        {num('background.paddingX', t('Width'), 0, 120)}
        {num('background.paddingY', t('Height'), 0, 120)}
      </Section>
      <Section title={t('Shadow')} enabled={on('shadow')} open={on('shadow')} onToggle={toggle('shadow')}>
        <ColorRow clip={props.clip} path={`${ST}.shadow.color`} label={t('Color')} />
        {num('shadow.opacity', t('Opacity'), 0, 100, 100, '%')}
        {num('shadow.blur', t('Blur'), 0, 60)}
        {num('shadow.distance', t('Distance'), 0, 60)}
        {num('shadow.angle', t('Angle'), -180, 180, 1, '°')}
      </Section>
      <Section title={t('Glow')} enabled={on('glow')} open={on('glow')} onToggle={toggle('glow')}>
        <ColorRow clip={props.clip} path={`${ST}.glow.color`} label={t('Color')} />
        {num('glow.intensity', t('Intensity'), 0, 200, 100, '%')}
        {num('glow.radius', t('Radius'), 1, 80)}
      </Section>
    </>
  );
}

/** Copies style, highlight and animation to every caption of the track. */
function styleTrack(clip: Clip & { trackId: string }): void {
  if (clip.kind.type !== 'caption') return;
  const { highlight, animation } = clip.kind;
  const style = liveObject<TextStyle>(clip, ST);
  const others = clipsOf(clip.trackId).filter((c) => c.id !== clip.id && c.kind.type === 'caption');
  if (!others.length) return;
  const place = clip.kind.visual;
  void run({
    type: 'batch',
    label: t('Style all captions'),
    commands: others.map((c) => ({
      type: 'setClipProps' as const,
      id: c.id,
      patch: patchAll({
        [ST]: style,
        'kind.highlight': highlight,
        'kind.animation': animation,
        'kind.visual.position': place.position,
        'kind.visual.scale': place.scale,
      }),
    })),
  }).then((ok) => {
    if (ok) toast(t('Style applied to {n} captions', { n: others.length }));
  });
}

export function TextPanel(props: { clip: Clip }): JSX.Element {
  const sub = (): string =>
    ui.inspectorSub.text === 'bubble' && isCaption() ? 'basic' : (ui.inspectorSub.text ?? 'basic');
  const isCaption = (): boolean => props.clip.kind.type === 'caption';
  /** Selected texts in the order they appear, to fill in a template quickly. */
  const texts = createMemo(() =>
    ui.selection
      .flatMap((id) => (project.clips[id]?.kind.type === 'text' ? (project.clips[id] ?? []) : []))
      .sort((a, b) => a.start - b.start)
      .slice(0, 12)
      .map((c) => c.id),
  );
  const letter = <K extends keyof SpanStyle>(key: K) => letterValue(props.clip, key);
  let trial: LiveEdit | null = null;
  const previewFont = (name: string | null): void => {
    if (name === null) {
      trial?.cancel();
      trial = null;
      return;
    }
    if (!trial || trial.closed) trial = beginLive(t('Font'), { kind: 'preview' });
    const s = letterStepAll(props.clip, 'fontFamily', name);
    trial.update(s.commands, { overrides: s.overrides ?? {} });
  };
  onCleanup(() => previewFont(null));
  const reset = (): void => {
    const base = catalog.textPresets[0]?.style;
    if (!base) return;
    applyStep(
      t('Reset style'),
      mergeSteps(
        ...targets(props.clip, ST).map((c) => {
          const values = {
            [ST]: { ...base, presetId: null, wrapWidth: c.kind.type === 'caption' ? 0.86 : 0.9 },
            'kind.spans': [],
          };
          return {
            commands: [{ type: 'setClipProps' as const, id: c.id, patch: patchAll(values) }],
            overrides: { [c.id]: values },
          };
        }),
      ),
    );
  };
  return (
    <div
      class="text-panel"
      onMouseDown={(e) => {
        // Buttons leave the keyboard with the text being edited.
        const s = textSession();
        const el = document.activeElement;
        if (s && el instanceof HTMLTextAreaElement && e.target.closest('button')) e.preventDefault();
      }}
    >
      <Tabs
        variant="segment"
        tabs={[
          { id: 'basic', label: t('Basic') },
          ...(isCaption() ? [] : [{ id: 'bubble', label: t('Bubble') }]),
          { id: 'effects', label: t('Effects') },
        ]}
        value={sub()}
        onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, text: id })}
      />
      <Show when={sub() === 'basic'}>
        <Show when={isTextClip(props.clip) && ui.selection.length === 1}>
          <div class="pad">
            <ContentField clip={props.clip} />
          </div>
        </Show>
        <Show when={texts().length > 1}>
          <Section title={t('Texts')}>
            <For each={texts()}>
              {(id) => (
                <Show when={project.clips[id]}>
                  {(c) => (
                    <div class="pad">
                      <ContentField clip={c()} />
                    </div>
                  )}
                </Show>
              )}
            </For>
          </Section>
        </Show>
        <Show when={hasLetters(props.clip)}>
          <div class="hint letters">{t('Font, size, style and colour apply to the selected letters.')}</div>
        </Show>
        <PresetGrid clip={props.clip} />
        <FontPicker
          value={!hasLetters(props.clip) && mixed(props.clip, `${ST}.fontFamily`) ? undefined : letter('fontFamily')}
          onPick={(name) => applyStep(t('Font'), letterStepAll(props.clip, 'fontFamily', name))}
          onPreview={previewFont}
        />
        <SizeRow clip={props.clip} />
        <PropertyRow label={t('Style')} inline>
          <div class="btn-row">
            <For each={TOGGLES}>
              {([k, icon, title]) => (
                <button
                  class={`icon-btn ${letter(k) ? 'active' : ''}`}
                  aria-label={k}
                  aria-pressed={letter(k) === true}
                  title={title}
                  onClick={() => toggleLetters(props.clip, k)}
                >
                  <Icon name={icon} size={14} />
                </button>
              )}
            </For>
          </div>
        </PropertyRow>
        <SelectRow
          clip={props.clip}
          path={`${ST}.case`}
          label={t('Case')}
          options={[
            { value: 'default', label: t('Default') },
            { value: 'upper', label: 'UPPER' },
            { value: 'lower', label: 'lower' },
            { value: 'title', label: t('Title') },
          ]}
        />
        <LetterColor clip={props.clip} field="color" label={t('Color')} />
        <Show when={hasLetters(props.clip)}>
          <LetterColor clip={props.clip} field="background" label={t('Highlight')} />
        </Show>
        <GradientSection clip={props.clip} />
        <Show when={isCaption()}>
          <WordHighlight clip={props.clip} />
        </Show>
        <Section title={t('Paragraph')}>
          <AlignRow clip={props.clip} />
          <NumRow
            clip={props.clip}
            path={`${ST}.letterSpacing`}
            label={t('Character spacing')}
            min={-20}
            max={100}
            def={0}
          />
          <NumRow
            clip={props.clip}
            path={`${ST}.lineSpacing`}
            label={t('Line spacing')}
            min={0.5}
            max={3}
            step={0.05}
            decimals={2}
            def={1.2}
          />
          <BoxRow clip={props.clip} field="wrapWidth" label={t('Box width')} def={0.9} />
          <BoxRow clip={props.clip} field="boxHeight" label={t('Box height')} def={0.4} />
          <SelectRow
            clip={props.clip}
            path={`${ST}.direction`}
            label={t('Direction')}
            options={[
              { value: 'auto', label: t('Automatic') },
              { value: 'ltr', label: t('Left to right') },
              { value: 'rtl', label: t('Right to left') },
            ]}
          />
          <SelectRow
            clip={props.clip}
            path={`${ST}.orientation`}
            label={t('Orientation')}
            options={[
              { value: 'horizontal', label: t('Horizontal') },
              { value: 'stacked', label: t('Vertical') },
            ]}
          />
          <NumRow clip={props.clip} path={`${ST}.curve`} label={t('Curve')} min={-100} max={100} def={0} />
        </Section>
        <NumRow
          clip={props.clip}
          path={`${ST}.textOpacity`}
          label={t('Fill opacity')}
          min={0}
          max={100}
          k={100}
          unit="%"
          def={1}
        />
        <EffectSections clip={props.clip} />
        <TransformPanel clip={props.clip} />
        <BlendPanel clip={props.clip} />
        <MotionBlurPanel clip={props.clip} />
        <div class="btn-row pad">
          <Show when={isCaption()}>
            <button class="btn small" onClick={() => styleTrack(props.clip as Clip & { trackId: string })}>
              {t('Apply style to all captions')}
            </button>
          </Show>
          <button class="btn small" onClick={reset}>
            {t('Reset style')}
          </button>
        </div>
      </Show>
      <Show when={sub() === 'bubble'}>
        <BubblePanel clip={props.clip} />
      </Show>
      <Show when={sub() === 'effects'}>
        <EffectStack clip={props.clip} />
      </Show>
    </div>
  );
}
