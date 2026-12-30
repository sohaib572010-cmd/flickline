import { For, Show, createEffect, createMemo, createResource, createSignal, on, onMount, type JSX } from 'solid-js';
import { createStore, unwrap } from 'solid-js/store';
import './export.css';
import { Checkbox, Dialog, Menu, Select, Tabs } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { NumberField } from '../../components/NumberField';
import { askChoice, askText } from '../../components/Prompt';
import { api } from '../../core/ipc';
import type { ExportCaps, ExportSettings, Resolution, SubtitleMode, TimeRange } from '../../core/ipc/model';
import { pref, setPref } from '../../core/library';
import { duration, fps, project } from '../../core/store/project';
import { exportJobs, openJobs, showExports } from '../../core/store/exports';
import { playhead } from '../../core/store/playback';
import { setUi, toast, ui } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { ltr, t } from '../../core/i18n';
import { jobs } from '../../core/store/jobs';
import { uuidv7 } from '../../core/util';
import {
  ANIMATION_NAMES,
  AUDIO_NAMES,
  CODEC_NAMES,
  DEFAULT,
  FPS,
  PRESETS,
  evenSize,
  fpsName,
  settle,
  toSettings,
  type ExportPreset,
  type Form,
  type Kind,
} from './form';

const parse = <T,>(json: string, or: T): T => {
  try {
    return JSON.parse(json) as T;
  } catch {
    return or;
  }
};

const saved = (): ExportPreset[] => parse<ExportPreset[]>(pref('export.presets', '[]'), []);

function Row(props: { label: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="frow">
      <span>{props.label}</span>
      {props.children}
    </div>
  );
}

/** The part of the timeline to export: the selected clips, the marked range or everything. */
function ranges(): { id: string; label: string; range: TimeRange | null }[] {
  const out: { id: string; label: string; range: TimeRange | null }[] = [
    { id: 'all', label: t('Whole timeline'), range: null },
  ];
  if (ui.inPoint !== null && ui.outPoint !== null && ui.outPoint > ui.inPoint)
    out.unshift({
      id: 'marks',
      label: t('In to out'),
      range: { start: ui.inPoint, duration: ui.outPoint - ui.inPoint },
    });
  const clips = ui.selection.flatMap((id) => project.clips[id] ?? []);
  if (clips.length) {
    const start = Math.min(...clips.map((c) => c.start));
    const end = Math.max(...clips.map((c) => c.start + c.duration));
    out.push({ id: 'selection', label: t('Selected clips'), range: { start, duration: end - start } });
  }
  return out;
}

export function ExportDialog(props: { onClose: () => void }): JSX.Element {
  const last = parse<{ form?: Partial<Form>; folder?: string; preset?: string }>(pref('export.last', '{}'), {});
  const [form, setForm] = createStore<Form>({ ...DEFAULT, ...last.form, title: '', comment: '' });
  const [preset, setPreset] = createSignal(last.preset ?? 'default');
  const [name, setName] = createSignal(project.name);
  const [folder, setFolder] = createSignal(last.folder ?? '');
  const [more, setMore] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const choices = ranges();
  const [part, setPart] = createSignal(ui.exportSelectedOnly ? 'selection' : (choices[0]?.id ?? 'all'));
  const range = (): TimeRange | null => choices.find((c) => c.id === part())?.range ?? null;
  const [caps] = createResource<ExportCaps | null>(() =>
    api()
      .exportCaps()
      .catch(() => null),
  );
  const [hw] = createResource(() =>
    api()
      .getSettings()
      .then((s) => s.performance.hwEncode)
      .catch(() => true),
  );

  /** Changes the form; what no longer fits together follows. */
  const set = (patch: Partial<Form>): void => {
    const next = { ...unwrap(form), ...patch };
    const c = caps();
    setForm(c ? settle(next, c) : next);
    setPreset('');
  };
  createEffect(on(caps, (c) => c && setForm(settle({ ...unwrap(form) }, c))));

  const settings = createMemo(() =>
    toSettings(form, {
      name: name(),
      folder: folder(),
      range: range(),
      canvas: project.settings?.canvas ?? { width: 1920, height: 1080 },
      fps: fps(),
      hwEncode: hw() ?? true,
    }),
  );
  const [estimate] = createResource(settings, (s) =>
    api()
      .estimateExport(s)
      .catch(() => 0),
  );
  const cover = createMemo(() => api().frameUrl(playhead(), 480));
  const box = () => caps()?.containers.find((c) => c.container === form.container);
  const codec = () => caps()?.codecs.find((c) => c.codec === form.codec);
  const smoothing = (): boolean =>
    Object.values(jobs).some((j) => j?.kind === 'smooth' && j.progress >= 0 && j.progress < 1);
  const missing = createMemo(() => Object.values(project.media).filter((m) => m.status !== 'ok').length);
  const hasMarkers = (): boolean => project.markers.length > 0;
  const hasCaptions = createMemo(() => Object.values(project.clips).some((c) => c.kind.type === 'caption'));

  onMount(() => {
    void api()
      .checkMedia()
      .catch(() => undefined);
    if (folder()) return;
    void api()
      .appPaths()
      .then((p) => setFolder((f) => f || p.exports))
      .catch(() => undefined);
  });

  const pickPreset = (id: string): void => {
    const p = [...PRESETS, ...saved()].find((x) => x.id === id);
    if (!p) return;
    set({ ...DEFAULT, ...p.form, title: form.title, author: form.author, comment: form.comment });
    setPreset(id);
  };
  const savePreset = async (): Promise<void> => {
    const label = (await askText(t('Save export preset'), '', { label: t('Name'), ok: t('Save') }))?.trim();
    if (!label) return;
    const { title: _t, comment: _c, ...keep } = unwrap(form);
    const p = { id: uuidv7(), name: label, form: { ...keep } };
    setPref('export.presets', JSON.stringify([...saved().filter((x) => x.name !== label), p]));
    setPreset(p.id);
  };
  const dropPreset = (): void => {
    setPref('export.presets', JSON.stringify(saved().filter((p) => p.id !== preset())));
    setPreset('');
  };

  /** Resolves the file to write, asking when it exists. Null = the user changed their mind. */
  const confirmTarget = async (s: ExportSettings): Promise<ExportSettings | null> => {
    const target = await api().exportTarget(s);
    if (!target.exists) return s;
    const choice = await askChoice(
      t('Replace the existing file?'),
      t('{path} already exists.', { path: target.path }),
      [
        { id: 'replace', label: t('Replace'), kind: 'danger' },
        { id: 'keep', label: t('Save as “{freeName}”', { freeName: target.freeName }), kind: 'primary' },
      ],
    );
    if (choice === 'replace') return { ...s, overwrite: true };
    return choice === 'keep' ? { ...s, name: target.freeName } : null;
  };
  const start = async (): Promise<void> => {
    if (busy()) return;
    setBusy(true);
    try {
      const job = await confirmTarget(settings());
      if (!job) return;
      const keep: Partial<Form> = { ...unwrap(form) };
      delete keep.title;
      delete keep.comment;
      setPref('export.last', JSON.stringify({ form: keep, folder: job.folder, preset: preset() }));
      await api().enqueueExport(job);
      showExports();
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const px = (): string => {
    const s = settings().video;
    return s?.size ? ltr(`${s.size[0]} × ${s.size[1]}`) : '';
  };
  const shapeDiffers = (): boolean => {
    const c = project.settings?.canvas;
    return (
      form.size === 'custom' &&
      !!c &&
      Math.abs(evenSize(form.width) / evenSize(form.height) - c.width / c.height) > 0.005
    );
  };
  const fpsRow = (): JSX.Element => (
    <Row label={t('Frame rate')}>
      <Select
        aria-label={t('Frame rate')}
        value={form.fps}
        onChange={(v) => set({ fps: v })}
        options={[
          { value: 'project', label: t('Project ({fps})', { fps: fpsName(fps()) }) },
          ...FPS.map(([value, label]) => ({ value, label })),
        ]}
      />
    </Row>
  );
  const sizeRow = (all: boolean): JSX.Element => (
    <Row label={t('Size')}>
      <Select
        aria-label={t('Size')}
        value={form.size}
        onChange={(v) => set({ size: v })}
        options={[
          ...(all
            ? [
                {
                  value: 'project' as const,
                  label: t('Project ({width} × {height})', {
                    width: project.settings?.canvas.width,
                    height: project.settings?.canvas.height,
                  }),
                },
              ]
            : []),
          ...(['480p', '720p', '1080p', '2k', '4k'] as Resolution[]).map((r) => ({
            value: r,
            label: r.endsWith('k') ? r.toUpperCase() : r,
          })),
          ...(all ? [{ value: 'custom' as const, label: t('Custom') }] : []),
        ]}
      />
    </Row>
  );
  const alphaRow = (): JSX.Element => (
    <Checkbox value={form.alpha} onChange={(v) => set({ alpha: v })} label={t('Transparent background')} />
  );
  const lossy = (): boolean => ['aac', 'mp3', 'opus'].includes(form.audio);
  const audioRows = (list: readonly (keyof typeof AUDIO_NAMES)[]): JSX.Element => (
    <>
      <Row label={t('Sound format')}>
        <Select
          aria-label={t('Sound format')}
          value={form.audio}
          onChange={(v) => set({ audio: v })}
          options={list.map((v) => ({ value: v, label: AUDIO_NAMES[v] }))}
        />
      </Row>
      <Show when={lossy()}>
        <Row label={t('Sound bit rate')}>
          <Select
            aria-label={t('Sound bit rate')}
            value={String(form.audioKbps)}
            onChange={(v) => set({ audioKbps: Number(v) })}
            options={['64', '96', '128', '192', '256', '320'].map((v) => ({ value: v, label: ltr(`${v} kbit/s`) }))}
          />
        </Row>
      </Show>
      <Show when={more() || form.kind === 'audio'}>
        <Row label={t('Sample rate')}>
          <Select
            aria-label={t('Sample rate')}
            value={String(form.sampleRate)}
            onChange={(v) => set({ sampleRate: Number(v) })}
            options={[
              { value: '44100', label: '44.1 kHz' },
              { value: '48000', label: '48 kHz' },
              ...(lossy() ? [] : [{ value: '96000', label: '96 kHz' }]),
            ]}
          />
        </Row>
        <Checkbox value={form.mono} onChange={(v) => set({ mono: v })} label={t('Mono')} />
      </Show>
    </>
  );

  return (
    <Dialog
      title={t('Export')}
      width={820}
      onClose={props.onClose}
      footer={
        <>
          <span class="muted export-sum">
            <Icon name="Film" size={13} /> {formatShort(range()?.duration ?? duration())}
            <Show when={estimate()}>
              {(b) => (
                <>
                  {' '}
                  {t('· about')}{' '}
                  {b() >= 1e9 ? ltr(`${(b() / 1e9).toFixed(1)} GB`) : ltr(`${Math.max(1, Math.round(b() / 1e6))} MB`)}
                </>
              )}
            </Show>
          </span>
          <Show when={exportJobs().length}>
            <button class="btn" onClick={showExports}>
              {t('Queue ({n})', { n: exportJobs().length })}
            </button>
          </Show>
          <button class="btn" onClick={props.onClose}>
            {t('Cancel')}
          </button>
          <button class="btn primary" onClick={() => void start()} disabled={busy() || !name().trim()}>
            {openJobs().length ? t('Add to queue') : t('Export')}
          </button>
        </>
      }
    >
      <div class="export-grid">
        <div class="export-side">
          <div class="export-cover">
            <Show when={cover()} fallback={<Icon name="Image" size={28} />}>
              {(src) => <img src={src()} alt="" />}
            </Show>
          </div>
          <button class="btn" onClick={() => setUi('dialog', 'cover')}>
            <Icon name="Pencil" size={13} /> {t('Edit cover')}
          </button>
          <button class="btn" onClick={() => setUi('dialog', 'still')}>
            <Icon name="Camera" size={13} /> {t('Save this frame as a picture…')}
          </button>
          <Show when={smoothing()}>
            <div class="offline-note" role="status">
              {t('Smooth slow motion is still being computed. An export started now blends pictures there instead.')}
            </div>
          </Show>
          <Show when={missing()}>
            <div class="offline-note">
              <span>{t('{missing} files are missing.', { missing: missing() })}</span>
              <button class="btn sm" onClick={() => setUi('dialog', 'relink')}>
                {t('Find them…')}
              </button>
            </div>
          </Show>
        </div>
        <div class="form">
          <Row label={t('Preset')}>
            <div class="export-pair">
              <Select
                aria-label={t('Preset')}
                value={preset()}
                onChange={pickPreset}
                options={[
                  ...(preset() ? [] : [{ value: '', label: t('Own settings') }]),
                  ...saved().map((p) => ({ value: p.id, label: p.name })),
                  ...PRESETS.map((p) => ({ value: p.id, label: p.name })),
                ]}
              />
              <button
                class="icon-btn"
                aria-label={t('Preset actions')}
                onClick={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  setMenu({ x: r.left, y: r.bottom + 4 });
                }}
              >
                <Icon name="Ellipsis" size={15} />
              </button>
            </div>
          </Row>
          <Row label={t('Name')}>
            <input
              class="field"
              dir="auto"
              aria-label={t('Name')}
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
          </Row>
          <Row label={t('Folder')}>
            <div class="export-pair">
              <input
                class="field"
                aria-label={t('Folder')}
                dir="ltr"
                value={folder()}
                onInput={(e) => setFolder(e.currentTarget.value)}
                onKeyDown={(e) => e.stopPropagation()}
              />
              <button
                class="icon-btn"
                title={t('Choose export folder')}
                aria-label={t('Choose export folder')}
                onClick={() =>
                  void api()
                    .pickFolder(t('Choose export folder'))
                    .then((p) => p && setFolder(p))
                }
              >
                <Icon name="FolderOpen" size={15} />
              </button>
            </div>
          </Row>
          <Show when={choices.length > 1}>
            <Row label={t('Part')}>
              <Select
                aria-label={t('Part')}
                value={part()}
                onChange={setPart}
                options={choices.map((c) => ({
                  value: c.id,
                  label: `${c.label} (${formatShort(c.range?.duration ?? duration())})`,
                }))}
              />
            </Row>
          </Show>
          <Tabs
            variant="segment"
            value={form.kind}
            onChange={(k) =>
              set({ kind: k as Kind, ...(k === 'images' && form.size.length > 5 ? { size: '1080p' } : {}) })
            }
            tabs={[
              { id: 'video', label: t('Video') },
              { id: 'audio', label: t('Sound only') },
              { id: 'animation', label: t('Animation') },
              { id: 'images', label: t('Pictures') },
            ]}
          />

          <Show when={form.kind === 'video'}>
            {sizeRow(true)}
            <Show when={form.size === 'custom'}>
              <Row label="">
                <div class="export-pair" dir="ltr">
                  <NumberField
                    aria-label={t('Width')}
                    value={form.width}
                    min={16}
                    max={8192}
                    step={2}
                    onInput={(v) => set({ width: Math.round(v) })}
                  />
                  ×
                  <NumberField
                    aria-label={t('Height')}
                    value={form.height}
                    min={16}
                    max={8192}
                    step={2}
                    onInput={(v) => set({ height: Math.round(v) })}
                  />
                  <Show when={evenSize(form.width) !== form.width || evenSize(form.height) !== form.height}>
                    <span class="muted">{t('becomes {px}', { px: px() })}</span>
                  </Show>
                </div>
              </Row>
            </Show>
            <Show when={shapeDiffers()}>
              <Row label={t('Other shape')}>
                <Select
                  aria-label={t('Other shape')}
                  value={form.fit}
                  onChange={(v) => set({ fit: v })}
                  options={[
                    { value: 'contain', label: t('Show everything, with bars') },
                    { value: 'cover', label: t('Fill, cut the edges off') },
                  ]}
                />
              </Row>
            </Show>
            {fpsRow()}
            <Row label={t('File type')}>
              <Select
                aria-label={t('File type')}
                value={form.container}
                onChange={(v) => set({ container: v })}
                options={(caps()?.containers ?? [{ container: form.container }]).map((c) => ({
                  value: c.container,
                  label: c.container.toUpperCase(),
                }))}
              />
            </Row>
            <Row label={t('Codec')}>
              <Select
                aria-label={t('Codec')}
                value={form.codec}
                onChange={(v) => set({ codec: v })}
                options={(box()?.codecs ?? [form.codec]).map((c) => ({ value: c, label: CODEC_NAMES[c] }))}
              />
            </Row>
            <Show when={form.codec !== 'prores'}>
              <Row label={t('Quality')}>
                <Select
                  aria-label={t('Quality')}
                  value={form.rate}
                  onChange={(v) => set({ rate: v })}
                  options={[
                    { value: 'lower', label: t('Smaller file') },
                    { value: 'recommended', label: t('Recommended') },
                    { value: 'higher', label: t('Higher') },
                    { value: 'quality', label: t('Constant quality') },
                    { value: 'custom', label: t('Bit rate') },
                    { value: 'targetSize', label: t('File size') },
                  ]}
                />
              </Row>
              <Show when={form.rate === 'custom'}>
                <Row label="">
                  <div class="export-pair">
                    <NumberField
                      aria-label={t('Bit rate')}
                      value={form.kbps}
                      min={100}
                      max={400000}
                      step={500}
                      unit="kbit/s"
                      onInput={(v) => set({ kbps: v })}
                    />
                    <Checkbox value={form.cbr} onChange={(v) => set({ cbr: v })} label={t('Constant')} />
                  </div>
                </Row>
              </Show>
              <Show when={form.rate === 'quality'}>
                <Row label="">
                  <div class="export-pair">
                    <NumberField
                      aria-label={t('Quality level')}
                      value={form.crf}
                      min={0}
                      max={51}
                      step={1}
                      onInput={(v) => set({ crf: Math.round(v) })}
                    />
                    <span class="muted">{t('lower is better, 18 to 28 is usual')}</span>
                  </div>
                </Row>
              </Show>
              <Show when={form.rate === 'targetSize'}>
                <Row label="">
                  <NumberField
                    aria-label={t('File size')}
                    value={form.mb}
                    min={0.5}
                    max={100000}
                    step={1}
                    unit="MB"
                    onInput={(v) => set({ mb: v })}
                  />
                </Row>
              </Show>
            </Show>
            <Checkbox value={form.sound} onChange={(v) => set({ sound: v })} label={t('Sound')} />
            <Show when={form.sound}>{audioRows(box()?.audio ?? [form.audio])}</Show>
            <Show when={hasCaptions()}>
              <Checkbox
                value={form.burnCaptions}
                onChange={(v) => set({ burnCaptions: v })}
                label={t('Draw captions into the picture')}
              />
              <Row label={t('Subtitles')}>
                <Select<SubtitleMode>
                  aria-label={t('Subtitles')}
                  value={form.subtitles}
                  onChange={(v) => set({ subtitles: v })}
                  options={[
                    { value: 'none', label: t('None') },
                    { value: 'track', label: t('Track in the video file') },
                    { value: 'file', label: t('SRT file next to it') },
                  ]}
                />
              </Row>
            </Show>
            <button class="export-more" aria-expanded={more()} onClick={() => setMore(!more())}>
              <Icon name={more() ? 'ChevronDown' : 'ChevronRight'} size={13} class="flip" /> {t('More settings')}
            </button>
            <Show when={more()}>
              <Row label={t('Encoder')}>
                <Select
                  aria-label={t('Encoder')}
                  value={form.encoder}
                  onChange={(v) => set({ encoder: v })}
                  options={[
                    { value: '', label: t('Automatic') },
                    ...(codec()?.encoders ?? []).map((e) => ({ value: e, label: e })),
                  ]}
                />
              </Row>
              <Row label={t('Encoding')}>
                <Select
                  aria-label={t('Encoding')}
                  value={form.speed}
                  onChange={(v) => set({ speed: v })}
                  options={[
                    { value: 'fast', label: t('Fast') },
                    { value: 'balanced', label: t('Balanced') },
                    { value: 'best', label: t('Best compression, slow') },
                  ]}
                />
              </Row>
              <Row label={t('Keyframe every')}>
                <div class="export-pair">
                  <NumberField
                    aria-label={t('Keyframe every')}
                    value={form.keySecs}
                    min={0}
                    max={20}
                    step={0.5}
                    unit="s"
                    onInput={(v) => set({ keySecs: v })}
                  />
                  <span class="muted">{t('0 = automatic')}</span>
                </div>
              </Row>
              <Show when={codec()?.tenBit && form.codec !== 'prores'}>
                <Checkbox
                  value={form.tenBit}
                  onChange={(v) => set({ tenBit: v })}
                  label={t('10 bits per colour (smoother gradients)')}
                />
              </Show>
              <Show when={codec()?.alpha.includes(form.container)}>{alphaRow()}</Show>
              <Show when={hasMarkers()}>
                <Checkbox
                  value={form.chapters}
                  onChange={(v) => set({ chapters: v })}
                  label={t('Markers become chapters')}
                />
              </Show>
              <For each={['title', 'author', 'comment'] as const}>
                {(k) => (
                  <Row label={{ title: t('Title'), author: t('Author'), comment: t('Comment') }[k]}>
                    <input
                      class="field"
                      dir="auto"
                      aria-label={k}
                      value={form[k]}
                      onInput={(e) => setForm(k, e.currentTarget.value)}
                      onKeyDown={(e) => e.stopPropagation()}
                    />
                  </Row>
                )}
              </For>
            </Show>
          </Show>

          <Show when={form.kind === 'audio'}>{audioRows(caps()?.audio ?? [form.audio])}</Show>

          <Show when={form.kind === 'animation'}>
            <Row label={t('Format')}>
              <Select
                aria-label={t('Format')}
                value={form.animation}
                onChange={(v) => set({ animation: v })}
                options={(caps()?.animations ?? [form.animation]).map((a) => ({
                  value: a,
                  label: ANIMATION_NAMES[a],
                }))}
              />
            </Row>
            <Row label={t('Width')}>
              <NumberField
                aria-label={t('Width')}
                value={form.animWidth}
                min={64}
                max={1920}
                step={10}
                unit="px"
                onInput={(v) => set({ animWidth: Math.round(v) })}
              />
            </Row>
            <Row label={t('Frame rate')}>
              <Select
                aria-label={t('Frame rate')}
                value={String(form.animFps)}
                onChange={(v) => set({ animFps: Number(v) })}
                options={['10', '12', '15', '20', '24', '25', '30'].map((v) => ({ value: v, label: v }))}
              />
            </Row>
            <Checkbox value={!form.once} onChange={(v) => set({ once: !v })} label={t('Repeat forever')} />
            <Show when={form.animation === 'gif'}>
              <Checkbox
                value={form.dither}
                onChange={(v) => set({ dither: v })}
                label={t('Dither (smoother colours)')}
              />
            </Show>
            {alphaRow()}
          </Show>

          <Show when={form.kind === 'images'}>
            <Row label={t('Format')}>
              <Select
                aria-label={t('Format')}
                value={form.image}
                onChange={(v) => set({ image: v })}
                options={[
                  { value: 'png', label: 'PNG' },
                  { value: 'jpeg', label: 'JPEG' },
                  { value: 'webp', label: 'WebP' },
                ]}
              />
            </Row>
            {sizeRow(false)}
            {fpsRow()}
            <Show when={form.image !== 'jpeg'}>{alphaRow()}</Show>
          </Show>
        </div>
      </div>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            onClose={() => setMenu(null)}
            items={[
              { label: t('Save these settings as a preset…'), action: () => void savePreset() },
              {
                label: t('Delete this preset'),
                disabled: !saved().some((p) => p.id === preset()),
                action: dropPreset,
              },
            ]}
          />
        )}
      </Show>
    </Dialog>
  );
}
