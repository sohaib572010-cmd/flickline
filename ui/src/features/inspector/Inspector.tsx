import { Match, Show, Switch, createEffect, createMemo, type JSX } from 'solid-js';
import { Tabs, type TabDef } from '../../components/Controls';
import { PropertyRow } from '../../components/PropertyRow';
import { Slider } from '../../components/Slider';
import * as A from '../../core/actions';
import type { Clip, EasePreset } from '../../core/ipc/model';
import { clipsOf, project, type ClipState } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { catalog } from '../../core/catalog';
import { FLICKS_PER_SECOND, fpsValue, secondsToFlicks } from '../../core/time';
import { Select } from '../../components/Controls';
import { t } from '../../core/i18n';
import {
  AdjustPanel,
  AnimationPanel,
  AudioPanel,
  BlendPanel,
  MotionBlurPanel,
  CanvasPanel,
  CutoutPanel,
  StabilizePanel,
  EffectParams,
  EffectStack,
  MaskPanel,
  SpeedPanel,
  TextPanel,
  TransformPanel,
  VoicePanel,
} from './panels';
import { AnimRow, SelectRow, gesture } from './rows';
import './inspector.css';
import { askText } from '../../components/Prompt';

function tabsFor(c: Clip): TabDef[] {
  const k = c.kind;
  switch (k.type) {
    case 'media': {
      const m = project.media[k.media];
      const audioOnly = m?.kind === 'audio' || k.audioOnly;
      if (audioOnly)
        return [
          { id: 'basic', label: 'Basic' },
          { id: 'voice', label: 'Voice changer' },
          { id: 'speed', label: 'Speed' },
        ];
      const tabs: TabDef[] = [{ id: 'video', label: 'Video' }];
      if (m?.info.hasAudio && !k.audio.muted) tabs.push({ id: 'audio', label: 'Audio' });
      if (m?.kind === 'video') tabs.push({ id: 'speed', label: 'Speed' });
      tabs.push({ id: 'animation', label: 'Animation' }, { id: 'adjustment', label: 'Adjustment' });
      return tabs;
    }
    case 'text':
    case 'caption':
      return [{ id: 'text', label: 'Text' }, ...(k.type === 'text' ? [{ id: 'animation', label: 'Animation' }] : [])];
    case 'sticker':
      return [
        { id: 'sticker', label: 'Sticker' },
        { id: 'animation', label: 'Animation' },
      ];
    case 'effect':
      return [{ id: 'fx', label: 'Special effects' }];
    case 'filter':
      return [{ id: 'filter', label: 'Filter' }];
    case 'adjustment':
      return [{ id: 'adjustment', label: 'Adjustment' }];
    case 'compound':
      return [{ id: 'video', label: 'Video' }];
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
      {row('Name:', project.name)}
      {row('Aspect ratio:', s()?.canvas.preset === 'original' ? 'Original' : (s()?.canvas.preset ?? ''))}
      {row('Resolution:', `${s()?.canvas.width ?? 0}×${s()?.canvas.height ?? 0}`)}
      {row('Color space:', 'Rec. 709 SDR')}
      {row('Frame rate:', `${fpsValue(s()?.fps ?? { num: 30, den: 1 }).toFixed(2)}fps`)}
      {row('Imported media:', s()?.copyMedia ? 'Copy to project' : 'Stay in original location')}
      {row('Proxy:', s()?.proxyMode ? 'Turned on' : 'Turned off')}
      {row('Arrange layers:', s()?.arrangeLayers ? 'Turned on' : 'Turned off')}
      {row('Media:', `${project.mediaOrder.length} files`)}
      <div style={{ 'margin-top': 'auto', display: 'flex', 'justify-content': 'flex-end' }}>
        <button class="btn" onClick={() => setUi('dialog', 'projectSettings')}>
          Modify
        </button>
      </div>
    </div>
  );
}

function TransitionInspector(props: { clipId: string }): JSX.Element {
  const clip = (): ClipState | undefined => project.clips[props.clipId];
  const tr = (): NonNullable<Clip['transitionOut']> | null | undefined => clip()?.transitionOut;
  const set = (patch: Partial<NonNullable<Clip['transitionOut']>>): void => {
    const c = clip();
    const cur = tr();
    if (c && cur) void A.run({ type: 'setTransition', clip: c.id, transition: { ...cur, ...patch } }, true);
  };
  const dur = gesture(
    () => 'Transition duration',
    (v: number) => set({ duration: secondsToFlicks(v) }),
  );
  const maxDur = (): number => {
    const c = clip();
    if (!c) return 5;
    const list = clipsOf(c.trackId);
    const next = list[list.findIndex((x) => x.id === c.id) + 1];
    return Math.min(5, Math.min(c.duration, next?.duration ?? c.duration) / FLICKS_PER_SECOND);
  };
  const eases: EasePreset[] = ['linear', 'easeIn', 'easeOut', 'easeInOut', 'outBack', 'outBounce'];
  return (
    <Show when={tr()}>
      {(cur) => (
        <div>
          <div class="panel-title">Transition</div>
          <PropertyRow label="Type" inline>
            <Select
              value={cur().kindId}
              options={catalog.transitions.map((x) => ({ value: x.id, label: `${x.category} · ${x.name}` }))}
              onChange={(v) => set({ kindId: v })}
            />
          </PropertyRow>
          <PropertyRow label={`Duration (max ${maxDur().toFixed(1)}s)`}>
            <Slider
              value={cur().duration / FLICKS_PER_SECOND}
              min={0.1}
              max={Math.max(0.1, maxDur())}
              step={0.1}
              onInput={dur.send}
              onStart={dur.start}
              onEnd={dur.end}
              aria-label="Transition duration"
            />
            <span class="mono">{(cur().duration / FLICKS_PER_SECOND).toFixed(1)}s</span>
          </PropertyRow>
          <PropertyRow label="Easing" inline>
            <Select
              value={cur().ease}
              options={eases.map((e) => ({ value: e, label: e }))}
              onChange={(v) => set({ ease: v })}
            />
          </PropertyRow>
          <div class="ifooter">
            <button
              class="btn"
              onClick={() => {
                const c = clip();
                if (c) void A.run({ type: 'applyTransitionToAll', track: c.trackId, transition: cur() });
              }}
            >
              {t('apply_all')}
            </button>
            <button
              class="btn"
              onClick={() => void A.run({ type: 'setTransition', clip: props.clipId, transition: null })}
            >
              Remove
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
  // Keep the active tab valid for the selected clip.
  createEffect(() => {
    const list = tabs();
    if (!list.length) return;
    if (!list.some((x) => x.id === ui.inspectorTab)) setUi('inspectorTab', list[0]?.id ?? '');
  });
  const videoSub = (): string => ui.inspectorSub.video ?? 'basic';
  const savePreset = async (c: Clip): Promise<void> => {
    const name = await askText('Save preset', `${c.name} preset`, { label: 'Preset name', ok: 'Save' });
    if (!name) return;
    await A.run({
      type: 'addPreset',
      preset: {
        id: crypto.randomUUID(),
        name,
        kind: ui.inspectorTab === 'adjustment' ? 'adjustment' : c.kind.type === 'text' ? 'text' : 'clip',
        data: c.kind,
      },
    });
  };
  return (
    <div class="inspector">
      <Switch
        fallback={
          <>
            <div class="panel-title">{t('details')}</div>
            <Details />
          </>
        }
      >
        <Match when={ui.selectedTransition}>{(id) => <TransitionInspector clipId={id()} />}</Match>
        <Match when={clip()}>
          {(c) => (
            <>
              <Tabs tabs={tabs()} value={ui.inspectorTab} onChange={(id) => setUi('inspectorTab', id)} />
              <div class="ibody">
                <Switch>
                  <Match when={ui.inspectorTab === 'video'}>
                    <Tabs
                      variant="segment"
                      tabs={[
                        { id: 'basic', label: 'Basic' },
                        { id: 'mask', label: 'Mask' },
                        { id: 'cutout', label: 'Cutout' },
                        { id: 'effects', label: 'Effects' },
                      ]}
                      value={videoSub()}
                      onChange={(id) => setUi('inspectorSub', { ...ui.inspectorSub, video: id })}
                    />
                    <Switch>
                      <Match when={videoSub() === 'basic'}>
                        <TransformPanel clip={c()} />
                        <BlendPanel clip={c()} />
                        <MotionBlurPanel clip={c()} />
                        <Show when={isVideoClip(c())}>
                          <StabilizePanel clip={c()} />
                        </Show>
                        <CanvasPanel />
                      </Match>
                      <Match when={videoSub() === 'mask'}>
                        <MaskPanel clip={c()} />
                      </Match>
                      <Match when={videoSub() === 'cutout'}>
                        <CutoutPanel clip={c()} />
                      </Match>
                      <Match when={videoSub() === 'effects'}>
                        <EffectStack clip={c()} />
                      </Match>
                    </Switch>
                  </Match>
                  <Match when={ui.inspectorTab === 'audio' || ui.inspectorTab === 'basic'}>
                    <AudioPanel clip={c()} />
                  </Match>
                  <Match when={ui.inspectorTab === 'voice'}>
                    <VoicePanel clip={c()} />
                  </Match>
                  <Match when={ui.inspectorTab === 'speed'}>
                    <SpeedPanel clip={c()} />
                  </Match>
                  <Match when={ui.inspectorTab === 'animation'}>
                    <AnimationPanel clip={c()} text={c().kind.type === 'text'} />
                  </Match>
                  <Match when={ui.inspectorTab === 'adjustment'}>
                    <AdjustPanel clip={c()} base="kind.adjustment" />
                  </Match>
                  <Match when={ui.inspectorTab === 'text'}>
                    <TextPanel clip={c()} />
                  </Match>
                  <Match when={ui.inspectorTab === 'sticker'}>
                    <TransformPanel clip={c()} />
                    <MotionBlurPanel clip={c()} />
                    <AnimRow
                      clip={c()}
                      path="kind.visual.opacity"
                      label="Opacity"
                      min={0}
                      max={100}
                      k={100}
                      def={100}
                    />
                  </Match>
                  <Match when={ui.inspectorTab === 'fx'}>
                    <div class="section">
                      <div class="shead">Details</div>
                      <EffectParams clip={c()} path="kind.effect" />
                    </div>
                  </Match>
                  <Match when={ui.inspectorTab === 'filter'}>
                    <SelectRow
                      clip={c()}
                      path="kind.filter.filterId"
                      label="Filter"
                      options={catalog.filters.map((f) => ({ value: f.id, label: `${f.category} · ${f.name}` }))}
                    />
                    <AnimRow
                      clip={c()}
                      path="kind.filter.intensity"
                      label="Intensity"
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
                  <button class="btn" onClick={() => void savePreset(c())}>
                    {t('save_preset')}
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
                            adjustment: ui.inspectorTab === 'adjustment',
                            filter: ui.inspectorTab === 'adjustment',
                            effects: false,
                            animation: ui.inspectorTab === 'animation',
                            speed: ui.inspectorTab === 'speed',
                            audio: ui.inspectorTab === 'audio',
                          },
                        })
                      }
                    >
                      {t('apply_all')}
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
