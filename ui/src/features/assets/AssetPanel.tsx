import { For, Match, Show, Switch, createMemo, createResource, createSignal, onCleanup, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { MediaAsset } from '../../core/ipc/model';
import { isMediaUsed, project } from '../../core/store/project';
import { setUi, toast, ui, type LeftTab } from '../../core/store/ui';
import { catalog, categoriesOf, type ShaderAsset } from '../../core/catalog';
import { loadingSfxId, playingSfxId, stopSfxPreview, toggleSfxPreview } from '../../core/sfxPreview';
import { formatShort } from '../../core/time';
import { t } from '../../core/i18n';
import { CaptionsTab } from './CaptionsTab';
import './assets.css';

const TABS: { id: LeftTab; icon: IconName }[] = [
  { id: 'import', icon: 'MonitorPlay' },
  { id: 'audio', icon: 'Music2' },
  { id: 'text', icon: 'Type' },
  { id: 'stickers', icon: 'Sticker' },
  { id: 'effects', icon: 'Sparkles' },
  { id: 'transitions', icon: 'ArrowLeftRight' },
  { id: 'captions', icon: 'Captions' },
  { id: 'filters', icon: 'Aperture' },
  { id: 'adjustment', icon: 'SlidersHorizontal' },
];

const dragData = (e: DragEvent, kind: string, id: string, ids?: string[]): void => {
  const dt = e.dataTransfer;
  if (!dt) return;
  // Only our own type: a URI list would make the native (wry) handler treat
  // the drag as an OS file drop and swallow it before the timeline sees it.
  dt.clearData();
  dt.setData('application/x-flickline', JSON.stringify({ kind, id, ids: ids ?? [id] }));
  dt.effectAllowed = 'copy';
};

/** Media-bin click: plain = tap to toggle source preview, Ctrl = multi-select, Shift = range. */
function clickMedia(e: MouseEvent, id: string, order: string[]): void {
  const sel = ui.mediaSelection;
  if (e.ctrlKey || e.metaKey) {
    setUi('mediaSelection', sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id]);
    return;
  }
  if (e.shiftKey && sel.length) {
    const anchor = order.indexOf(sel[sel.length - 1] ?? id);
    const at = order.indexOf(id);
    if (anchor >= 0 && at >= 0) {
      const [a, b] = anchor < at ? [anchor, at] : [at, anchor];
      setUi('mediaSelection', order.slice(a, b + 1));
      return;
    }
  }
  if (ui.sourcePreviewId === id) {
    setUi('sourcePreviewId', null);
    setUi('mediaSelection', []);
    return;
  }
  setUi('mediaSelection', [id]);
  setUi('sourcePreviewId', id);
}

function clearMediaSelection(): void {
  setUi('mediaSelection', []);
  setUi('sourcePreviewId', null);
}

function SubNav(props: {
  items: { id: string; label: string; group?: boolean }[];
  value: string;
  onChange: (id: string) => void;
}): JSX.Element {
  return (
    <div class="subnav">
      <For each={props.items}>
        {(it) => (
          <button
            class={`${it.group ? 'group' : ''} ${props.value === it.id ? 'active' : ''}`}
            onClick={() => props.onChange(it.id)}
          >
            {it.group && <Icon name="ChevronDown" size={12} />}
            {it.label}
          </button>
        )}
      </For>
    </div>
  );
}

function Search(props: { value: string; onInput: (v: string) => void; placeholder: string }): JSX.Element {
  return (
    <div class="asearch">
      <Icon name="Search" size={14} />
      <input
        placeholder={props.placeholder}
        value={props.value}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onKeyDown={(e) => e.stopPropagation()}
      />
      <Show when={props.value}>
        <button aria-label="Clear" onClick={() => props.onInput('')}>
          <Icon name="X" size={13} />
        </button>
      </Show>
    </div>
  );
}

// ---------------------------------------------------------------- media

function MediaCard(props: { m: MediaAsset; order: string[] }): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [posterFailed, setPosterFailed] = createSignal(false);
  const isAudio = (): boolean => props.m.kind === 'audio';
  const poster = (): string | null => (isAudio() || posterFailed() ? null : api().posterUrl(props.m));
  const icon = (): IconName => (isAudio() ? 'AudioLines' : props.m.kind === 'video' ? 'Film' : 'Image');
  const selected = (): boolean => ui.mediaSelection.includes(props.m.id);
  const previewing = (): boolean => ui.sourcePreviewId === props.m.id;
  return (
    <div
      class="acard media"
      classList={{ selected: selected(), previewing: previewing(), offline: props.m.status !== 'ok' }}
      role="option"
      aria-selected={selected()}
      title={props.m.name}
      draggable={true}
      onDragStart={(e) => {
        // Dragging an unselected card drags just that card.
        const ids = selected() ? ui.mediaSelection.filter((id) => project.media[id]) : [props.m.id];
        if (!selected()) setUi('mediaSelection', [props.m.id]);
        dragData(e, 'media', props.m.id, ids);
      }}
      onClick={(e) => {
        e.stopPropagation();
        clickMedia(e, props.m.id, props.order);
      }}
      onDblClick={() => {
        setUi('sourcePreviewId', null);
        void A.addMedia(props.m);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        if (!selected()) setUi('mediaSelection', [props.m.id]);
        setMenu({
          x: e.clientX,
          y: e.clientY,
          items: [
            {
              label: previewing() ? 'Close preview' : 'Preview source',
              action: () => {
                if (previewing()) {
                  setUi('sourcePreviewId', null);
                  setUi('mediaSelection', []);
                } else {
                  setUi('mediaSelection', [props.m.id]);
                  setUi('sourcePreviewId', props.m.id);
                }
              },
            },
            { label: 'Add to timeline', action: () => void A.addMedia(props.m) },
            {
              label: 'Create proxy',
              disabled: props.m.kind !== 'video',
              action: () => (api().generateProxy(props.m.id), toast(`Generating proxy for ${props.m.name}`)),
            },
            {
              label: 'Extract audio',
              disabled: props.m.kind !== 'video' || !props.m.info.hasAudio,
              action: () =>
                void api()
                  .extractAudio(props.m.id)
                  .then((a) => toast(`Extracted ${a.name}`))
                  .catch((err: unknown) => toast(String(err), 'error')),
            },
            { label: 'Reveal in file manager', action: () => void api().revealInFolder(props.m.path) },
            { label: 'Relink missing media…', action: () => setUi('dialog', 'relink') },
            { separator: true },
            {
              label: ui.mediaSelection.length > 1 ? `Remove ${ui.mediaSelection.length} items` : 'Remove',
              shortcut: 'Delete',
              action: () => void A.removeMedia(selected() ? ui.mediaSelection : [props.m.id]),
            },
            {
              label: 'Properties',
              action: () =>
                toast(
                  `${props.m.name} · ${props.m.info.width}×${props.m.info.height} · ${props.m.info.videoCodec ?? props.m.info.audioCodec ?? props.m.kind}`,
                ),
            },
          ],
        });
      }}
    >
      <div class={`thumb wide ${isAudio() ? 'audio-thumb' : ''}`}>
        <Show
          when={poster()}
          fallback={
            <Show when={isAudio()} fallback={<Icon name={icon()} size={22} class="muted" />}>
              <span class="wave-art" aria-hidden="true">
                <For each={[5, 9, 14, 8, 12, 18, 10, 6, 13, 16, 9, 5, 11, 7]}>
                  {(h) => <i style={{ height: `${h * 4}%` }} />}
                </For>
              </span>
            </Show>
          }
        >
          {(p) => <img src={p()} alt="" loading="lazy" draggable={false} onError={() => setPosterFailed(true)} />}
        </Show>
        <Show when={selected()}>
          <span class="sel-check" aria-hidden="true">
            <Icon name="Check" size={11} />
          </span>
        </Show>
        <Show when={isMediaUsed(props.m.id)}>
          <span class="badge-tl">{t('added')}</span>
        </Show>
        <Show when={previewing()}>
          <span class="badge-bl preview">
            <Icon name="Eye" size={10} /> Preview
          </span>
        </Show>
        <Show when={props.m.info.duration > 0}>
          <span class="badge-tr mono">{formatShort(props.m.info.duration)}</span>
        </Show>
        <Show when={props.m.status !== 'ok'}>
          <span class="badge-bl warn">⚠</span>
        </Show>
        <button
          class="add"
          aria-label="Add to timeline"
          onClick={(e) => (e.stopPropagation(), void A.addMedia(props.m))}
        >
          <Icon name="Plus" size={13} />
        </button>
      </div>
      <div class="name">{props.m.name}</div>
      <Show when={menu()}>
        {(mm) => <Menu x={mm().x} y={mm().y} items={mm().items} onClose={() => setMenu(null)} />}
      </Show>
    </div>
  );
}

function ImportTab(): JSX.Element {
  const [sub, setSub] = createSignal('media');
  const [q, setQ] = createSignal('');
  const [filter, setFilter] = createSignal<'all' | 'video' | 'audio' | 'image'>('all');
  const [sort, setSort] = createSignal<'name' | 'date' | 'duration' | 'type'>('date');
  const list = createMemo(() => {
    const f = filter();
    const ms = project.mediaOrder
      .map((id) => project.media[id])
      .filter((m): m is MediaAsset => !!m)
      .filter((m) => m.name.toLowerCase().includes(q().toLowerCase()))
      .filter((m) => f === 'all' || (f === 'image' ? m.kind === 'image' || m.kind === 'animatedImage' : m.kind === f));
    const s = sort();
    if (s === 'name') return [...ms].sort((a, b) => a.name.localeCompare(b.name));
    if (s === 'duration') return [...ms].sort((a, b) => b.info.duration - a.info.duration);
    if (s === 'type') return [...ms].sort((a, b) => a.kind.localeCompare(b.kind));
    return ms;
  });
  return (
    <div class="tab-body">
      <SubNav
        items={[
          { id: 'device', label: 'Device', group: true },
          { id: 'media', label: 'Media' },
          { id: 'presets', label: 'Your presets' },
        ]}
        value={sub()}
        onChange={(v) => v !== 'device' && setSub(v)}
      />
      <div class="tab-content">
        <Switch>
          <Match when={sub() === 'presets'}>
            <PresetsList kind="clip" />
          </Match>
          <Match when={!project.mediaOrder.length}>
            <button class="dropzone" onClick={() => void A.pickAndImportMedia()}>
              <span class="plus">
                <Icon name="Plus" size={18} />
              </span>
              <b>{t('import.title')}</b>
              <span class="muted">{t('import.hint')}</span>
            </button>
          </Match>
          <Match when={true}>
            <div class="atoolbar">
              <button class="btn" onClick={() => void A.pickAndImportMedia()}>
                <Icon name="CirclePlus" size={14} /> Import
              </button>
              <Search value={q()} onInput={setQ} placeholder="Search media" />
              <select class="field sm" value={filter()} onChange={(e) => setFilter(e.currentTarget.value as 'all')}>
                <option value="all">All</option>
                <option value="video">Video</option>
                <option value="audio">Audio</option>
                <option value="image">Image</option>
              </select>
              <select class="field sm" value={sort()} onChange={(e) => setSort(e.currentTarget.value as 'name')}>
                <option value="date">Date</option>
                <option value="name">Name</option>
                <option value="duration">Duration</option>
                <option value="type">Type</option>
              </select>
            </div>
            <Show when={list().some((m) => m.status !== 'ok')}>
              <div
                class="atoolbar"
                style={{ background: 'rgba(255,159,10,0.12)', 'border-radius': '6px', margin: '0 8px 6px' }}
              >
                <span style={{ flex: 1, 'font-size': '11.5px', color: '#ffd34d' }}>Some media files are offline</span>
                <button class="btn" onClick={() => setUi('dialog', 'relink')}>
                  Relink…
                </button>
              </div>
            </Show>
            <div
              class="grid-cards wide"
              role="listbox"
              aria-multiselectable="true"
              onClick={(e) => e.target === e.currentTarget && clearMediaSelection()}
            >
              <For each={list()}>{(m) => <MediaCard m={m} order={list().map((x) => x.id)} />}</For>
            </div>
            <Show when={ui.mediaSelection.length > 1}>
              <div class="sel-bar">
                <span>{ui.mediaSelection.length} selected</span>
                <button class="btn sm" onClick={() => void A.addMediaSelection()}>
                  <Icon name="Plus" size={13} /> Add to timeline
                </button>
                <button class="btn sm ghost" onClick={clearMediaSelection}>
                  Clear
                </button>
              </div>
            </Show>
          </Match>
        </Switch>
      </div>
    </div>
  );
}

function PresetsList(props: { kind: 'clip' | 'adjustment' | 'text' }): JSX.Element {
  const items = (): typeof project.presets => project.presets.filter((p) => p.kind === props.kind);
  return (
    <Show
      when={items().length}
      fallback={<div class="empty-note muted">No presets yet. Use “Save as preset” in the inspector or clip menu.</div>}
    >
      <div class="list">
        <For each={items()}>
          {(p) => (
            <div class="lrow">
              <Icon name="Bookmark" size={14} />
              <span>{p.name}</span>
              <button
                class="icon-btn"
                aria-label="Delete preset"
                onClick={() => void A.run({ type: 'removePreset', id: p.id })}
              >
                <Icon name="Trash2" size={13} />
              </button>
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}

// ---------------------------------------------------------------- audio

function AudioTab(): JSX.Element {
  const [sub, setSub] = createSignal('music');
  const [sfxQ, setSfxQ] = createSignal('');
  const [sfxCat, setSfxCat] = createSignal('All');
  onCleanup(() => stopSfxPreview());

  const audio = (): MediaAsset[] =>
    project.mediaOrder.map((id) => project.media[id]).filter((m): m is MediaAsset => m?.kind === 'audio');
  const recordings = (): MediaAsset[] => audio().filter((m) => m.name.startsWith('voiceover_'));
  const sfxCats = createMemo(() => ['All', ...categoriesOf(catalog.sfx)]);
  const filteredSfx = createMemo(() => {
    const query = sfxQ().trim().toLowerCase();
    const cat = sfxCat();
    return catalog.sfx.filter(
      (s) =>
        (cat === 'All' || s.category === cat) &&
        (!query || s.name.toLowerCase().includes(query) || s.category.toLowerCase().includes(query)),
    );
  });
  const addSfx = (file: string): Promise<void> => A.addSfx(file);
  const fmtSfxDur = (secs: number): string => (secs < 1 ? `${Math.round(secs * 1000)}ms` : `${secs.toFixed(1)}s`);

  return (
    <div class="tab-body">
      <SubNav
        items={[
          { id: 'music', label: 'Music' },
          { id: 'sfx', label: 'Sound effects' },
          { id: 'extract', label: 'Extract audio' },
          { id: 'rec', label: 'Recordings' },
        ]}
        value={sub()}
        onChange={(v) => {
          stopSfxPreview();
          setSub(v);
        }}
      />
      <div class="tab-content">
        <Switch>
          <Match when={sub() === 'music'}>
            <Show
              when={audio().length}
              fallback={<div class="empty-note muted">Imported audio files appear here.</div>}
            >
              <div class="list">
                <For each={audio()}>
                  {(m) => (
                    <div
                      class="arow"
                      classList={{
                        selected: ui.mediaSelection.includes(m.id),
                        previewing: ui.sourcePreviewId === m.id,
                      }}
                      draggable={true}
                      title="Click to preview (click again to close) · Double-click or drag to add"
                      onDragStart={(e) => dragData(e, 'media', m.id)}
                      onClick={(e) =>
                        clickMedia(
                          e,
                          m.id,
                          audio().map((x) => x.id),
                        )
                      }
                      onDblClick={() => {
                        setUi('sourcePreviewId', null);
                        void A.addMedia(m, { type: 'auto' });
                      }}
                    >
                      <span class="cov">
                        <Icon name={ui.sourcePreviewId === m.id ? 'Volume2' : 'Music'} size={16} />
                      </span>
                      <div class="meta">
                        <b>{m.name}</b>
                        <span class="muted mono">
                          {formatShort(m.info.duration)}
                          {ui.sourcePreviewId === m.id ? ' · Previewing' : ''}
                        </span>
                      </div>
                      <button
                        class="icon-btn"
                        aria-label="Add"
                        onClick={(e) => (e.stopPropagation(), void A.addMedia(m, { type: 'auto' }))}
                      >
                        <Icon name="Plus" size={15} />
                      </button>
                    </div>
                  )}
                </For>
              </div>
            </Show>
            <button class="btn" style={{ margin: '10px 12px' }} onClick={() => void A.pickAndImportMedia()}>
              <Icon name="CirclePlus" size={14} /> Import audio
            </button>
          </Match>
          <Match when={sub() === 'sfx'}>
            <div class="atoolbar">
              <Search value={sfxQ()} onInput={setSfxQ} placeholder="Search sound effects" />
            </div>
            <div class="sfx-cats" role="tablist" aria-label="Sound effect categories">
              <For each={sfxCats()}>
                {(cat) => (
                  <button
                    class={`sfx-cat ${sfxCat() === cat ? 'active' : ''}`}
                    role="tab"
                    aria-selected={sfxCat() === cat}
                    onClick={() => setSfxCat(cat)}
                  >
                    {cat}
                  </button>
                )}
              </For>
            </div>
            <div class="list">
              <For each={filteredSfx()}>
                {(s) => {
                  const isPlaying = (): boolean => playingSfxId() === s.id;
                  const isLoading = (): boolean => loadingSfxId() === s.id;
                  return (
                    <div
                      class="arow sfx-row"
                      classList={{ playing: isPlaying() }}
                      draggable={true}
                      title="Click to preview sound · Double-click or drag to add to timeline"
                      onDragStart={(e) => dragData(e, 'sfx', s.file)}
                      onClick={() => void toggleSfxPreview(s.id, s.file)}
                      onDblClick={() => void addSfx(s.file)}
                    >
                      <button
                        class={`cov sfx-play ${isPlaying() ? 'playing' : ''}`}
                        type="button"
                        aria-label={isPlaying() ? `Stop ${s.name}` : `Preview ${s.name}`}
                        title={isPlaying() ? 'Stop preview' : 'Preview sound'}
                        onClick={(e) => {
                          e.stopPropagation();
                          void toggleSfxPreview(s.id, s.file);
                        }}
                      >
                        <Icon name={isPlaying() ? 'Square' : isLoading() ? 'Loader2' : 'Play'} size={14} />
                      </button>
                      <div class="meta">
                        <b>{s.name}</b>
                        <span class="muted">
                          {s.category} · <span class="mono">{fmtSfxDur(s.duration)}</span>
                        </span>
                      </div>
                      <button
                        class="icon-btn"
                        aria-label={`Add ${s.name} to timeline`}
                        title="Add to timeline"
                        onClick={(e) => {
                          e.stopPropagation();
                          void addSfx(s.file);
                        }}
                      >
                        <Icon name="Plus" size={15} />
                      </button>
                    </div>
                  );
                }}
              </For>
              <Show when={!filteredSfx().length}>
                <div class="empty-note muted">No sound effects match “{sfxQ()}”.</div>
              </Show>
            </div>
          </Match>
          <Match when={sub() === 'extract'}>
            <div class="empty-note">
              <p class="muted">Extract audio from an imported video file or the selected timeline clip.</p>
              <div style={{ display: 'flex', gap: '8px', 'justify-content': 'center', 'flex-wrap': 'wrap' }}>
                <button
                  class="btn primary"
                  disabled={!A.selectedClips().some((c) => c.kind.type === 'media')}
                  onClick={() => void A.separateAudio()}
                >
                  Separate selected clip
                </button>
                <button
                  class="btn"
                  onClick={() => {
                    const vid = project.mediaOrder
                      .map((id) => project.media[id])
                      .find((m) => m?.kind === 'video' && m.info.hasAudio);
                    if (!vid) return toast('Import a video with audio first', 'error');
                    void api()
                      .extractAudio(vid.id)
                      .then((a) => toast(`Extracted ${a.name}`))
                      .catch((e: unknown) => toast(String(e), 'error'));
                  }}
                >
                  Extract from video
                </button>
              </div>
            </div>
          </Match>
          <Match when={sub() === 'rec'}>
            <div class="empty-note">
              <Show when={recordings().length} fallback={<p class="muted">Voiceover recordings appear here.</p>}>
                <div class="list" style={{ 'margin-bottom': '10px', 'text-align': 'left', width: '100%' }}>
                  <For each={recordings()}>
                    {(m) => (
                      <div
                        class="arow"
                        classList={{
                          selected: ui.mediaSelection.includes(m.id),
                          previewing: ui.sourcePreviewId === m.id,
                        }}
                        draggable={true}
                        title="Click to preview (click again to close) · Double-click or drag to add"
                        onDragStart={(e) => dragData(e, 'media', m.id)}
                        onClick={(e) =>
                          clickMedia(
                            e,
                            m.id,
                            recordings().map((x) => x.id),
                          )
                        }
                        onDblClick={() => {
                          setUi('sourcePreviewId', null);
                          void A.addMedia(m, { type: 'auto' });
                        }}
                      >
                        <span class="cov">
                          <Icon name={ui.sourcePreviewId === m.id ? 'Volume2' : 'Mic'} size={16} />
                        </span>
                        <div class="meta">
                          <b>{m.name}</b>
                          <span class="muted mono">
                            {formatShort(m.info.duration)}
                            {ui.sourcePreviewId === m.id ? ' · Previewing' : ''}
                          </span>
                        </div>
                        <button
                          class="icon-btn"
                          aria-label="Add"
                          onClick={(e) => (e.stopPropagation(), void A.addMedia(m, { type: 'auto' }))}
                        >
                          <Icon name="Plus" size={15} />
                        </button>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
              <button class="btn primary" onClick={() => setUi('dialog', 'record')}>
                <Icon name="Mic" size={14} /> Record voiceover
              </button>
            </div>
          </Match>
        </Switch>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- text

function TextTab(): JSX.Element {
  const [sub, setSub] = createSignal('default');
  const css = (c: { r: number; g: number; b: number; a: number }): string =>
    `rgba(${Math.round(c.r * 255)},${Math.round(c.g * 255)},${Math.round(c.b * 255)},${c.a})`;
  const addPreset = async (id: string): Promise<void> => {
    const p = catalog.textPresets.find((x) => x.id === id);
    await A.addText(p?.name ?? 'Default text');
    const c = A.selectedClips()[0];
    if (c && p) await A.run({ type: 'setClipProps', id: c.id, patch: { kind: { style: p.style } } });
  };
  const addTemplate = async (id: string): Promise<void> => {
    const tpl = catalog.templates.find((x) => x.id === id);
    if (!tpl) return;
    const base = A.selectedClips()[0]?.start ?? 0;
    const at = Math.max(base, 0);
    for (const l of tpl.layers) {
      const p = catalog.textPresets.find((x) => x.id === l.preset);
      A.seek(Math.round(at + l.start * 705_600_000));
      await A.addText(l.text);
      const c = A.selectedClips()[0];
      if (!c) continue;
      const dur = Math.round(l.duration * 705_600_000);
      await A.run({ type: 'trimClip', id: c.id, edge: 'end', newTime: c.start + dur, ripple: false }, true);
      await A.run({
        type: 'setClipProps',
        id: c.id,
        patch: {
          kind: {
            style: { ...(p?.style ?? {}), fontSize: l.fontSize },
            visual: { position: { base: l.position } },
            animation: {
              in: l.animIn ? { presetId: l.animIn, duration: 600_000_000 } : null,
              out: l.animOut ? { presetId: l.animOut, duration: 400_000_000 } : null,
            },
          },
        },
      });
    }
  };
  return (
    <div class="tab-body">
      <SubNav
        items={[
          { id: 'add', label: 'Add text', group: true },
          { id: 'default', label: 'Default' },
          { id: 'presets', label: 'Effects' },
          { id: 'templates', label: 'Text template' },
          { id: 'captions', label: 'Local captions' },
        ]}
        value={sub()}
        onChange={(v) => v !== 'add' && setSub(v)}
      />
      <div class="tab-content">
        <Switch>
          <Match when={sub() === 'default'}>
            <div class="grid-cards">
              <div
                class="acard"
                draggable={true}
                onDragStart={(e) => dragData(e, 'text', 'default')}
                onClick={() => void A.addText()}
              >
                <div class="thumb text-thumb">
                  <span style={{ 'font-size': '15px', 'font-weight': 600 }}>Default text</span>
                  <span class="add" style={{ display: 'flex' }}>
                    <Icon name="Plus" size={13} />
                  </span>
                </div>
                <div class="name">Default text</div>
              </div>
            </div>
          </Match>
          <Match when={sub() === 'presets'}>
            <div class="grid-cards">
              <For each={catalog.textPresets}>
                {(p) => (
                  <div
                    class="acard"
                    draggable={true}
                    onDragStart={(e) => dragData(e, 'text', p.id)}
                    onClick={() => void addPreset(p.id)}
                  >
                    <div class="thumb text-thumb">
                      <span
                        style={{
                          color: css(p.style.color),
                          'font-weight': p.style.bold ? 800 : 500,
                          'font-style': p.style.italic ? 'italic' : 'normal',
                          '-webkit-text-stroke': p.style.stroke.enabled
                            ? `1.2px ${css(p.style.stroke.color)}`
                            : undefined,
                          'text-shadow': p.style.glow.enabled
                            ? `0 0 8px ${css(p.style.glow.color)}`
                            : p.style.shadow.enabled
                              ? `2px 2px 2px ${css(p.style.shadow.color)}`
                              : undefined,
                          background: p.style.background.enabled
                            ? css({ ...p.style.background.color, a: p.style.background.opacity })
                            : undefined,
                          padding: p.style.background.enabled ? '1px 6px' : undefined,
                          'border-radius': '4px',
                          'font-size': '20px',
                        }}
                      >
                        Abc
                      </span>
                    </div>
                    <div class="name">{p.name}</div>
                  </div>
                )}
              </For>
            </div>
          </Match>
          <Match when={sub() === 'templates'}>
            <div class="grid-cards">
              <For each={catalog.templates}>
                {(tp) => (
                  <div class="acard" onClick={() => void addTemplate(tp.id)}>
                    <div class="thumb text-thumb tpl">
                      <span style={{ 'font-weight': 800, 'font-size': '12px', 'text-align': 'center' }}>
                        {tp.layers[0]?.text}
                      </span>
                    </div>
                    <div class="name">{tp.name}</div>
                  </div>
                )}
              </For>
            </div>
          </Match>
          <Match when={sub() === 'captions'}>
            <CaptionsTab importOnly />
          </Match>
        </Switch>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- shader grids

function ShaderGrid(props: {
  items: ShaderAsset[];
  kind: 'effect' | 'transition';
  onAdd: (id: string) => void;
  placeholder: string;
}): JSX.Element {
  const cats = createMemo(() => ['Trending', ...categoriesOf(props.items)]);
  const [cat, setCat] = createSignal('Trending');
  const [q, setQ] = createSignal('');
  const shown = (): ShaderAsset[] => {
    const query = q().toLowerCase();
    const base =
      cat() === 'Trending'
        ? props.items.filter((_, i) => i % 3 === 0)
        : props.items.filter((i) => i.category === cat());
    return (query ? props.items : base).filter((i) => i.name.toLowerCase().includes(query));
  };
  const hue = (id: string): number => Array.from(id).reduce((h, ch) => (h * 31 + ch.charCodeAt(0)) % 360, 7);
  return (
    <div class="tab-body">
      <SubNav
        items={[
          { id: '__group', label: props.kind === 'effect' ? 'Video effects' : 'Transitions', group: true },
          ...cats().map((c) => ({ id: c, label: c })),
        ]}
        value={cat()}
        onChange={(v) => v !== '__group' && setCat(v)}
      />
      <div class="tab-content">
        <div class="atoolbar">
          <Search value={q()} onInput={setQ} placeholder={props.placeholder} />
        </div>
        <div class="section-label">{q() ? 'Results' : cat()}</div>
        <div class="grid-cards">
          <For each={shown()}>
            {(it) => (
              <div
                class="acard"
                draggable={true}
                onDragStart={(e) => dragData(e, props.kind, it.id)}
                onClick={() => props.onAdd(it.id)}
              >
                <div class={`thumb fx ${props.kind}`} style={{ '--h': `${hue(it.id)}` }}>
                  <Icon name={props.kind === 'effect' ? 'Sparkles' : 'ArrowLeftRight'} size={20} />
                  <button class="add" aria-label="Add" onClick={(e) => (e.stopPropagation(), props.onAdd(it.id))}>
                    <Icon name="Plus" size={13} />
                  </button>
                </div>
                <div class="name">{it.name}</div>
              </div>
            )}
          </For>
        </div>
      </div>
    </div>
  );
}

function StickersTab(): JSX.Element {
  const cats = [...categoriesOf(catalog.stickers), 'Imported'];
  const [cat, setCat] = createSignal(cats[0] ?? 'Emoji');
  const [custom, { refetch }] = createResource(() => api().listCustomStickers());
  const doImport = async (): Promise<void> => {
    try {
      const added = await api().importStickers();
      if (added.length) {
        await refetch();
        toast(`Imported ${added.length} sticker(s)`);
      }
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <div class="tab-body">
      <SubNav items={cats.map((c) => ({ id: c, label: c }))} value={cat()} onChange={setCat} />
      <div class="tab-content">
        <Show when={cat() === 'Imported'}>
          <div class="atoolbar">
            <button class="btn" onClick={() => void doImport()}>
              <Icon name="CirclePlus" size={14} /> Import stickers
            </button>
          </div>
          <Show
            when={(custom() ?? []).length}
            fallback={<div class="empty-note muted">Import PNG, SVG, GIF or WebP stickers.</div>}
          >
            <div class="grid-cards small">
              <For each={custom() ?? []}>
                {(s) => (
                  <div
                    class="acard"
                    draggable={true}
                    onDragStart={(e) => dragData(e, 'sticker', s.id)}
                    onClick={() => void A.addSticker(s.id)}
                    title={s.name}
                  >
                    <div class="thumb sticker">
                      <img src={s.path} alt={s.name} style={{ 'max-width': '80%', 'max-height': '80%' }} />
                    </div>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </Show>
        <Show when={cat() !== 'Imported'}>
          <div class="grid-cards small">
            <For each={catalog.stickers.filter((s) => s.category === cat())}>
              {(s) => (
                <div
                  class="acard"
                  draggable={true}
                  onDragStart={(e) => dragData(e, 'sticker', s.id)}
                  onClick={() => void A.addSticker(s.id)}
                  title={s.glyph}
                >
                  <div class={`thumb sticker ${s.animation ? 'animated' : ''}`}>
                    <span>{s.glyph}</span>
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}

function FiltersTab(): JSX.Element {
  const cats = categoriesOf(catalog.filters);
  const [cat, setCat] = createSignal(cats[0] ?? 'Featured');
  const [custom, { refetch }] = createResource(() => api().listCustomLuts());
  const doImport = async (): Promise<void> => {
    try {
      const added = await api().importLut();
      if (added) {
        await refetch();
        toast(`Imported LUT: ${added.name}`);
      }
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const tone = (id: string): string => {
    if (id.includes('mono') || id.includes('silver') || id.includes('ink')) return 'grayscale(1)';
    if (id.includes('warm') || id.includes('golden') || id.includes('honey') || id.includes('desert'))
      return 'sepia(.45) saturate(1.3)';
    if (id.includes('cool') || id.includes('arctic') || id.includes('moon') || id.includes('midnight'))
      return 'hue-rotate(190deg) saturate(.8)';
    if (id.includes('neon') || id.includes('cyber')) return 'hue-rotate(260deg) saturate(1.6)';
    if (id.includes('fade') || id.includes('matte') || id.includes('pastel')) return 'contrast(.8) brightness(1.1)';
    return 'saturate(1.25) contrast(1.05)';
  };
  return (
    <div class="tab-body">
      <SubNav
        items={[...cats.map((c) => ({ id: c, label: c })), { id: 'imported', label: 'Imported LUTs' }]}
        value={cat()}
        onChange={setCat}
      />
      <div class="tab-content">
        <Show when={cat() === 'imported'}>
          <div class="atoolbar">
            <button class="btn" onClick={() => void doImport()}>
              <Icon name="CirclePlus" size={14} /> Import .cube LUT
            </button>
          </div>
          <Show
            when={(custom() ?? []).length}
            fallback={<div class="empty-note muted">Import standard 3D .cube LUTs (sizes 17–65).</div>}
          >
            <div class="grid-cards">
              <For each={custom() ?? []}>
                {(f) => (
                  <div
                    class="acard"
                    draggable={true}
                    onDragStart={(e) => dragData(e, 'filter', f.id)}
                    onClick={() => void A.applyFilter(f.id)}
                  >
                    <div class="thumb filter-thumb" />
                    <div class="name">{f.name}</div>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </Show>
        <Show when={cat() !== 'imported'}>
          <div class="grid-cards">
            <For each={catalog.filters.filter((f) => f.category === cat())}>
              {(f) => (
                <div
                  class="acard"
                  draggable={true}
                  onDragStart={(e) => dragData(e, 'filter', f.id)}
                  onClick={() => void A.applyFilter(f.id)}
                >
                  <div class="thumb filter-thumb" style={{ filter: tone(f.id) }} />
                  <div class="name">{f.name}</div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}

function AdjustmentTab(): JSX.Element {
  return (
    <div class="tab-body">
      <SubNav items={[{ id: 'custom', label: 'Custom' }]} value="custom" onChange={() => undefined} />
      <div class="tab-content">
        <div class="grid-cards">
          <div class="acard" onClick={() => void A.addAdjustmentClip()}>
            <div class="thumb text-thumb">
              <Icon name="SlidersHorizontal" size={22} />
            </div>
            <div class="name">Add adjustment layer</div>
          </div>
        </div>
        <div class="section-label">Your presets</div>
        <PresetsList kind="adjustment" />
      </div>
    </div>
  );
}

export function AssetPanel(): JSX.Element {
  let strip!: HTMLDivElement;
  return (
    <div class="asset-panel">
      <div class="atabs-wrap">
        <div class="atabs" ref={strip}>
          <For each={TABS}>
            {(tab) => (
              <button class={`atab ${ui.leftTab === tab.id ? 'active' : ''}`} onClick={() => setUi('leftTab', tab.id)}>
                <Icon name={tab.icon} size={17} />
                <span>{t(`tab.${tab.id}`)}</span>
              </button>
            )}
          </For>
        </div>
        <button
          class="icon-btn more"
          aria-label="Scroll tabs"
          onClick={() => strip.scrollBy({ left: strip.scrollLeft > 10 ? -400 : 400, behavior: 'smooth' })}
        >
          <Icon name="ChevronsRight" size={16} />
        </button>
      </div>
      <Switch>
        <Match when={ui.leftTab === 'import'}>
          <ImportTab />
        </Match>
        <Match when={ui.leftTab === 'audio'}>
          <AudioTab />
        </Match>
        <Match when={ui.leftTab === 'text'}>
          <TextTab />
        </Match>
        <Match when={ui.leftTab === 'stickers'}>
          <StickersTab />
        </Match>
        <Match when={ui.leftTab === 'effects'}>
          <ShaderGrid
            items={catalog.effects}
            kind="effect"
            onAdd={(id) => void A.applyEffect(id)}
            placeholder="Search for effects"
          />
        </Match>
        <Match when={ui.leftTab === 'transitions'}>
          <ShaderGrid
            items={catalog.transitions}
            kind="transition"
            onAdd={(id) => void A.addTransition(id)}
            placeholder="Search transitions"
          />
        </Match>
        <Match when={ui.leftTab === 'captions'}>
          <CaptionsTab />
        </Match>
        <Match when={ui.leftTab === 'filters'}>
          <FiltersTab />
        </Match>
        <Match when={ui.leftTab === 'adjustment'}>
          <AdjustmentTab />
        </Match>
      </Switch>
    </div>
  );
}
