import { For, Match, Show, Switch, createMemo, type JSX } from 'solid-js';
import { Tabs, type TabDef } from '../../components/Controls';
import { PropertyRow } from '../../components/PropertyRow';
import { Slider } from '../../components/Slider';
import * as A from '../../core/actions';
import { saveClipPreset } from '../../core/savePreset';
import type { Clip, Color, EasePreset } from '../../core/ipc/model';
import { clipsOf, project, type ClipState } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { catalog } from '../../core/catalog';
import { parseHex } from '../../core/color';
import { liveOnly, liveValue } from '../../core/live';
import { FLICKS_PER_SECOND, fpsValue, secondsToFlicks } from '../../core/time';
import { Select } from '../../components/Controls';
import { ltr, t } from '../../core/i18n';
import {
  AdjustPanel,
  AnimationPanel,
  AudioPanel,
  BlendPanel,
  MotionBlurPanel,
  PanZoomPanel,
  CutoutPanel,
  StabilizePanel,
  EffectParams,
  EffectStack,
  SpeedPanel,
  TransformPanel,
  VoicePanel,
} from './panels';
import { BLACK, CanvasPanel, ColorLine, CornerPinPanel, MaskPanel, MattePanel, ShapePanel, StickerLook } from './looks';
import { AnimRow, SelectRow, StepRow, gesture } from './rows';
import { TextPanel } from './TextPanel';
import './inspector.css';

function tabsFor(c: Clip): TabDef[] {
  const k = c.kind;
  switch (k.type) {
    case 'media': {
      const m = project.media[k.media];
      const audioOnly = m?.kind === 'audio' || k.audioOnly;
      if (audioOnly)
        return [
          { id: 'basic', label: t('Basic') },
          { id: 'voice', label: t('Voice changer') },
          { id: 'speed', label: t('Speed') },
        ];
      const tabs: TabDef[] = [{ id: 'video', label: t('Video') }];
      if (m?.info.hasAudio && !k.audio.muted) tabs.push({ id: 'audio', label: t('Audio') });
      if (m?.kind === 'video') tabs.push({ id: 'speed', label: t('Speed') });
      tabs.push({ id: 'animation', label: t('Animation') }, { id: 'adjustment', label: t('Adjustment') });
      return tabs;
    }
    case 'text':
    case 'caption':
      return [
        { id: 'text', label: t('Text') },
        ...(k.type === 'text' ? [{ id: 'effects', label: t('Effects') }] : []),
        { id: 'animation', label: t('Animation') },
      ];
    case 'sticker':
      return [
        { id: 'sticker', label: t('Sticker') },
        { id: 'effects', label: t('Effects') },
        { id: 'animation', label: t('Animation') },
      ];
    case 'shape':
      return [
        { id: 'shape', label: t('Shape') },
        { id: 'place', label: t('Transform') },
        { id: 'mask', label: t('Mask') },
        { id: 'effects', label: t('Effects') },
        { id: 'animation', label: t('Animation') },
      ];
    case 'effect':
      return [{ id: 'fx', label: t('Special effects') }];
    case 'filter':
      return [{ id: 'filter', label: t('Filter') }];
    case 'adjustment':
      return [
        { id: 'adjustment', label: t('Adjustment') },
        { id: 'mask', label: t('Mask') },
        { id: 'effects', label: t('Effects') },
      ];
    case 'compound':
      return [
        { id: 'video', label: t('Video') },
        { id: 'audio', label: t('Audio') },
        { id: 'speed', label: t('Speed') },
        { id: 'animation', label: t('Animation') },
        { id: 'adjustment', label: t('Adjustment') },
      ];
  }
}

function Details(): JSX.Element {
  const s = (): typeof project.settings => project.settings;
  const row = (label: string, value: string): JSX.Element => (
    <div class="drow">
      <span class="muted">{label}</span>
      <span>{value}</span>
    </div>
  );
  return (
    <div class="details">
      {row(t('Name:'), project.name)}
      {row(t('Aspect ratio:'), s()?.canvas.preset === 'original' ? t('Original') : (s()?.canvas.preset ?? ''))}
      {row(t('Resolution:'), ltr(`${s()?.canvas.width ?? 0}×${s()?.canvas.height ?? 0}`))}
      {row(t('Frame rate:'), `${fpsValue(s()?.fps ?? { num: 30, den: 1 }).toFixed(2)}fps`)}
      {row(t('Imported media:'), s()?.copyMedia ? t('Copy to project') : t('Stay in original location'))}
      {row(
        t('Proxy:'),
        { auto: t('Automatic'), always: t('For every video'), never: t('Off') }[s()?.proxies ?? 'auto'],
      )}
      {row(t('Arrange layers:'), s()?.arrangeLayers ? t('Turned on') : t('Turned off'))}
      {row(t('Media:'), t('{n} files', { n: project.mediaOrder.length }))}
      <div style={{ 'margin-top': 'auto', display: 'flex', 'justify-content': 'flex-end' }}>
        <button class="btn" onClick={() => setUi('dialog', 'projectSettings')}>
          {t('Modify')}
        </button>
      </div>
    </div>
  );
}

const AUDIO_FADES = [
  { value: 'audio.equalPower', label: t('Even loudness') },
  { value: 'audio.linear', label: t('Straight') },
  { value: 'audio.exponential', label: t('Slow start') },
];

function TransitionInspector(props: { clipId: string }): JSX.Element {
  const clip = (): ClipState | undefined => project.clips[props.clipId];
  const tr = (): NonNullable<Clip['transitionOut']> | null | undefined => clip()?.transitionOut;
  const set = (patch: Partial<NonNullable<Clip['transitionOut']>>): void => {
    const c = clip();
    const cur = tr();
    if (c && cur) void A.run({ type: 'setTransition', clip: c.id, transition: { ...cur, ...patch } }, true);
  };
  const dur = gesture(
    () => t('Transition duration'),
    (_at, v: number) => {
      const c = clip();
      const cur = tr();
      if (!c || !cur) return null;
      const transition = { ...cur, duration: secondsToFlicks(v) };
      return {
        commands: [{ type: 'setTransition', clip: c.id, transition }],
        overrides: { [c.id]: { 'transitionOut.duration': transition.duration } },
      };
    },
  );
  const shownDur = (): number => {
    const c = clip();
    return ((c && liveValue<number>(c, 'transitionOut.duration')) ?? 0) / FLICKS_PER_SECOND;
  };
  const maxDur = (): number => {
    const c = clip();
    if (!c) return 5;
    const list = clipsOf(c.trackId);
    const next = list[list.findIndex((x) => x.id === c.id) + 1];
    return Math.min(5, Math.min(c.duration, next?.duration ?? c.duration) / FLICKS_PER_SECOND);
  };
  const sound = (): boolean => tr()?.kindId.startsWith('audio.') ?? false;
  const def = (): (typeof catalog.transitions)[number] | undefined =>
    catalog.transitions.find((x) => x.id === tr()?.kindId);
  const eases: EasePreset[] = ['linear', 'easeIn', 'easeOut', 'easeInOut', 'outBack', 'outBounce'];
  return (
    <Show when={tr()}>
      {(cur) => (
        <div>
          <div class="panel-title">{t('Transition')}</div>
          <PropertyRow label={t('Type')} inline>
            <Select
              value={cur().kindId}
              options={
                sound()
                  ? AUDIO_FADES
                  : catalog.transitions.map((x) => ({ value: x.id, label: `${x.category} · ${x.name}` }))
              }
              onChange={(v) => set({ kindId: v, params: {}, colors: {} })}
            />
          </PropertyRow>
          <PropertyRow label={t('Duration (max {maxDur}s)', { maxDur: maxDur().toFixed(1) })}>
            <Slider
              value={shownDur()}
              min={0.1}
              max={Math.max(0.1, maxDur())}
              step={0.1}
              onInput={dur.send}
              onStart={dur.start}
              onEnd={dur.end}
              aria-label={t('Transition duration')}
            />
            <span class="mono">{shownDur().toFixed(1)}s</span>
          </PropertyRow>
          <PropertyRow label={t('Place')} inline>
            <Select
              value={cur().align ?? 'center'}
              options={[
                { value: 'center', label: t('Across the cut') },
                { value: 'start', label: t('After the cut') },
                { value: 'end', label: t('Before the cut') },
              ]}
              onChange={(align) => set({ align })}
            />
          </PropertyRow>
          <For each={def()?.params ?? []}>
            {(p) => (
              <StepRow
                label={p.name}
                value={
                  liveOnly<number>(props.clipId, `transitionOut.params.${p.id}`) ?? cur().params[p.id] ?? p.default
                }
                min={p.min}
                max={p.max}
                step={(p.max - p.min) / 100}
                decimals={2}
                def={p.default}
                onStep={(v) => ({
                  commands: [
                    {
                      type: 'setTransition',
                      clip: props.clipId,
                      transition: { ...cur(), params: { ...cur().params, [p.id]: v } },
                    },
                  ],
                  overrides: { [props.clipId]: { [`transitionOut.params.${p.id}`]: v } },
                })}
              />
            )}
          </For>
          <For each={def()?.colors ?? []}>
            {(x) => {
              const key = `transitionOut.colors.${x.id}`;
              const g = gesture(
                () => x.name,
                (_at, color: Color) => ({
                  commands: [
                    {
                      type: 'setTransition',
                      clip: props.clipId,
                      transition: { ...cur(), colors: { ...cur().colors, [x.id]: color } },
                    },
                  ],
                  overrides: { [props.clipId]: { [key]: color } },
                }),
              );
              return (
                <ColorLine
                  label={x.name}
                  value={liveOnly<Color>(props.clipId, key) ?? cur().colors?.[x.id] ?? parseHex(x.default) ?? BLACK}
                  onInput={g.send}
                  onStart={g.start}
                  onEnd={g.end}
                />
              );
            }}
          </For>
          <Show when={!sound()}>
            <PropertyRow label={t('Easing')} inline>
              <Select
                value={cur().ease}
                options={eases.map((e) => ({ value: e, label: e }))}
                onChange={(v) => set({ ease: v })}
              />
            </PropertyRow>
          </Show>
          <div class="ifooter">
            <button
              class="btn"
              onClick={() => {
                const c = clip();
                if (c) void A.run({ type: 'applyTransitionToAll', track: c.trackId, transition: cur() });
              }}
            >
              {t('Apply to all')}
            </button>
            <button
              class="btn"
              onClick={() => void A.run({ type: 'setTransition', clip: props.clipId, transition: null })}
            >
              {t('Remove')}
            </button>
          </div>
        </div>
      )}
    </Show>
  );
}

/** Media clip whose source is a video file (stabilization applies). */
function isVideoClip(c: Clip): boolean {
  const k = c.kind;
  return k.type === 'media' && project.media[k.media]?.kind === 'video';
}

const onMain = (c: ClipState): boolean => !!project.tracks[c.trackId]?.isMain;

export function Inspector(): JSX.Element {
  const clip = (): ClipState | undefined => {
    const id = ui.selection[0];
    return id ? project.clips[id] : undefined;
  };
  // Memoize tabs by structural signature so property edits never rebuild the tab bar.
  const tabs = createMemo(
    () => {
      const c = clip();
      return c ? tabsFor(c) : [];
    },
    [],
    {
      equals: (a, b) => a.length === b.length && a.every((t, i) => t.id === b[i]?.id && t.label === b[i]?.label),
    },
  );
  // The chosen tab when this kind of clip has it. Derived, so that a panel never sees a clip of another kind.
  const tab = createMemo(() => {
    const list = tabs();
    return list.some((x) => x.id === ui.inspectorTab) ? ui.inspectorTab : (list[0]?.id ?? '');
  });
  const videoSub = (): string => {
    const sub = ui.inspectorSub.video ?? 'basic';
    return sub === 'cutout' && clip()?.kind.type !== 'media' ? 'basic' : sub;
  };
  return (
    <div class="inspector">
      <Switch
        fallback={
          <>
            <div class="panel-title">{t('Details')}</div>
            <Details />
          </>
        }
      >
        <Match when={ui.selectedTransition}>{(id) => <TransitionInspector clipId={id()} />}</Match>
        <Match when={clip()}>
          {(c) => (
            <>
              <Tabs tabs={tabs()} value={tab()} onChange={(id) => setUi('inspectorTab', id)} />
              <div class="ibody">
                <Switch>
                  <Match when={tab() === 'video'}>
                    <Tabs
                      variant="segment"
                      tabs={[
                        { id: 'basic', label: t('Basic') },
                        { id: 'mask', label: t('Mask') },
                        ...(c().kind.type === 'media' ? [{ id: 'cutout', label: t('Cutout') }] : []),
                        { id: 'effects', label: t('Effects') },
                      ]}
                      value={videoSub()}
                      onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, video: id })}
                    />
                    <Switch>
                      <Match when={videoSub() === 'basic'}>
                        <TransformPanel clip={c()} />
                        <BlendPanel clip={c()} />
                        <PanZoomPanel clip={c()} />
                        <MotionBlurPanel clip={c()} />
                        <Show when={isVideoClip(c())}>
                          <StabilizePanel clip={c()} />
                        </Show>
                        <CornerPinPanel clip={c()} />
                        <CanvasPanel {...(onMain(c()) ? { clip: c() } : {})} />
                      </Match>
                      <Match when={videoSub() === 'mask'}>
                        <MaskPanel clip={c()} />
                        <MattePanel clip={c()} />
                      </Match>
                      <Match when={videoSub() === 'cutout'}>
                        <CutoutPanel clip={c()} />
                      </Match>
                      <Match when={videoSub() === 'effects'}>
                        <EffectStack clip={c()} />
                      </Match>
                    </Switch>
                  </Match>
                  <Match when={tab() === 'audio' || tab() === 'basic'}>
                    <AudioPanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'voice'}>
                    <VoicePanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'speed'}>
                    <SpeedPanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'animation'}>
                    <AnimationPanel clip={c()} text={c().kind.type === 'text' || c().kind.type === 'caption'} />
                  </Match>
                  <Match when={tab() === 'adjustment'}>
                    <AdjustPanel clip={c()} base="kind.adjustment" />
                  </Match>
                  <Match when={tab() === 'text'}>
                    <TextPanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'sticker'}>
                    <TransformPanel clip={c()} />
                    <BlendPanel clip={c()} />
                    <StickerLook clip={c()} />
                    <MotionBlurPanel clip={c()} />
                    <CornerPinPanel clip={c()} />
                    <MattePanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'shape'}>
                    <ShapePanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'place'}>
                    <TransformPanel clip={c()} />
                    <BlendPanel clip={c()} />
                    <MotionBlurPanel clip={c()} />
                    <CornerPinPanel clip={c()} />
                    <MattePanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'mask'}>
                    <MaskPanel clip={c()} />
                  </Match>
                  <Match when={tab() === 'effects'}>
                    <EffectStack clip={c()} />
                  </Match>
                  <Match when={tab() === 'fx'}>
                    <div class="section">
                      <div class="shead">{t('Details')}</div>
                      <EffectParams clip={c()} path="kind.effect" />
                    </div>
                  </Match>
                  <Match when={tab() === 'filter'}>
                    <SelectRow
                      clip={c()}
                      path="kind.filter.filterId"
                      label={t('Filter')}
                      options={catalog.filters.map((f) => ({ value: f.id, label: `${f.category} · ${f.name}` }))}
                    />
                    <AnimRow
                      clip={c()}
                      path="kind.filter.intensity"
                      label={t('Intensity')}
                      min={0}
                      max={100}
                      k={100}
                      def={100}
                    />
                  </Match>
                </Switch>
              </div>
              <Show when={['media', 'text', 'adjustment'].includes(c().kind.type)}>
                <div class="ifooter">
                  <button class="btn" onClick={() => void saveClipPreset(project.clips[c().id])}>
                    {t('Save as preset')}
                  </button>
                  <Show when={c().kind.type === 'media'}>
                    <button
                      class="btn primary"
                      onClick={() =>
                        void A.run({
                          type: 'applyToAll',
                          source: c().id,
                          mask: {
                            transform: false,
                            blend: false,
                            mask: false,
                            adjustment: tab() === 'adjustment',
                            filter: tab() === 'adjustment',
                            effects: false,
                            animation: tab() === 'animation',
                            speed: tab() === 'speed',
                            audio: tab() === 'audio',
                          },
                        })
                      }
                    >
                      {t('Apply to all')}
                    </button>
                  </Show>
                </div>
              </Show>
            </>
          )}
        </Match>
      </Switch>
    </div>
  );
}
