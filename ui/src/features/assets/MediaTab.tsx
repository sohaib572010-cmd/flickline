import { For, Match, Show, Switch, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { Dialog, Menu, type MenuItem } from '../../components/Controls';
import * as A from '../../core/actions';
import { dragItem, registerZone } from '../../core/dnd';
import { ltr, t } from '../../core/i18n';
import { api } from '../../core/ipc';
import type { Bin, MediaAsset, Subclip } from '../../core/ipc/model';
import { pref, setPref } from '../../core/library';
import { openSource, removeSubclip, renameSubclip, setMarks } from '../../core/source';
import { isMediaUsed, project } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { filmstripOf } from '../timeline/media';
import { LABEL_COLORS } from '../timeline/labels';
import { Search } from './common';
import {
  FILTERS,
  SORTS,
  addNow,
  childrenOf,
  clearMedia,
  clickMedia,
  crumbs,
  goBin,
  mediaMenu,
  moveToBin,
  newBin,
  openBin,
  removeBin,
  renameBin,
  shownMedia,
} from './media';

const bytes = (n: number): string =>
  n >= 1e9
    ? `${(n / 1e9).toFixed(2)} GB`
    : n >= 1e6
      ? `${(n / 1e6).toFixed(1)} MB`
      : `${Math.max(1, Math.round(n / 1e3))} kB`;

const isAudio = (m: MediaAsset): boolean => m.kind === 'audio';
const iconOf = (m: MediaAsset): IconName => (isAudio(m) ? 'AudioLines' : m.kind === 'video' ? 'Film' : 'Image');

function Info(props: { m: MediaAsset; onClose: () => void }): JSX.Element {
  const rows = (): [string, string][] => {
    const m = props.m;
    const i = m.info;
    const fps = i.fps ? i.fps.num / i.fps.den : 0;
    return (
      [
        [t('Name'), m.name],
        [t('Location'), m.path],
        [t('Size'), i.fileSize ? bytes(i.fileSize) : ''],
        [t('Format'), i.container],
        [t('Duration'), i.duration ? formatShort(i.duration) : ''],
        [
          t('Picture'),
          i.width
            ? `${ltr(`${i.width} × ${i.height}`)}${i.rotation ? t(', turned {angle}°', { angle: i.rotation }) : ''}`
            : '',
        ],
        [t('Frame rate'), fps ? `${+fps.toFixed(3)} fps${i.vfr ? t(' (variable)') : ''}` : ''],
        [
          t('Video codec'),
          i.videoCodec ? `${i.videoCodec}, ${i.pixFmt ?? ''}, ${t('{n} bit', { n: i.bitDepth })}` : '',
        ],
        [
          t('Audio codec'),
          i.audioCodec
            ? t('{audioCodec}, {i} kHz, {channels} channels', {
                audioCodec: i.audioCodec,
                i: i.sampleRate / 1000,
                channels: i.channels,
              })
            : '',
        ],
        [t('Audio tracks'), (i.audioStreams?.length ?? 0) > 1 ? String(i.audioStreams?.length) : ''],
        [t('Used'), isMediaUsed(m.id) ? t('Yes') : t('No')],
        [t('Status'), m.status === 'ok' ? '' : t('File is missing')],
      ] as [string, string][]
    ).filter(([, v]) => v);
  };
  return (
    <Dialog title={t('Properties')} width={480} onClose={props.onClose}>
      <dl class="info-list">
        <For each={rows()}>
          {([k, v]) => (
            <>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </>
          )}
        </For>
      </dl>
    </Dialog>
  );
}

/** Picture of a file; moving over it runs through the video. */
function Picture(props: { m: MediaAsset }): JSX.Element {
  const [failed, setFailed] = createSignal(false);
  const [at, setAt] = createSignal<JSX.CSSProperties | null>(null);
  const [mark, setMark] = createSignal(0);
  const poster = (): string | null => (isAudio(props.m) || failed() ? null : api().posterUrl(props.m));
  const scrub = (e: PointerEvent): void => {
    if (props.m.kind !== 'video' || e.buttons) {
      setAt(null);
      return;
    }
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const k = Math.max(0, Math.min(0.999, (e.clientX - r.left) / r.width));
    const s = filmstripOf(props.m.id);
    if (!s?.strip.sheets.length) return;
    const n = Math.floor((k * props.m.info.duration) / 705_600_000 / s.strip.level);
    const sheet = Math.floor(n / s.strip.perSheet);
    const img = s.images[sheet];
    if (!img?.complete || !img.naturalWidth) return;
    const cols = Math.max(1, Math.round(img.naturalWidth / s.strip.thumbWidth));
    const col = Math.min(cols - 1, n % s.strip.perSheet);
    setMark(k * 100);
    setAt({
      'background-image': `url("${img.src}")`,
      'background-size': `${cols * 100}% 100%`,
      'background-position': `${cols > 1 ? (col / (cols - 1)) * 100 : 0}% 0`,
      'aspect-ratio': `${s.strip.thumbWidth} / ${s.strip.thumbHeight}`,
    });
  };
  return (
    <div class="pic" onPointerMove={scrub} onPointerLeave={() => setAt(null)}>
      <Show
        when={poster()}
        fallback={
          <Show when={isAudio(props.m)} fallback={<Icon name={iconOf(props.m)} size={22} class="muted" />}>
            <span class="wave-art" aria-hidden="true">
              <For each={[5, 9, 14, 8, 12, 18, 10, 6, 13, 16, 9, 5, 11, 7]}>
                {(h) => <i style={{ height: `${h * 4}%` }} />}
              </For>
            </span>
          </Show>
        }
      >
        {(p) => <img src={p()} alt="" loading="lazy" draggable={false} onError={() => setFailed(true)} />}
      </Show>
      <Show when={at()}>
        {(s) => (
          <span class="scrub" aria-hidden="true">
            <i class="frame" style={s()} />
            <i class="mark" style={{ left: `${mark()}%` }} />
          </span>
        )}
      </Show>
    </div>
  );
}

function MediaCard(props: { m: MediaAsset; order: string[]; list: boolean }): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [info, setInfo] = createSignal(false);
  const selected = (): boolean => ui.mediaSelection.includes(props.m.id);
  const previewing = (): boolean => ui.sourcePreviewId === props.m.id;
  const addButton = (): JSX.Element => (
    <button
      class={props.list ? 'icon-btn' : 'add'}
      aria-label={t('Add {name} to timeline', { name: props.m.name })}
      onClick={(e) => (e.stopPropagation(), void A.addMedia(props.m))}
    >
      <Icon name="Plus" size={13} />
    </button>
  );
  return (
    <div
      class={props.list ? 'mrow media' : 'acard media'}
      classList={{ selected: selected(), previewing: previewing(), offline: props.m.status !== 'ok' }}
      role="option"
      tabIndex={0}
      aria-selected={selected()}
      title={props.m.name}
      onPointerDown={dragItem(
        // Dragging an unselected card drags just that card.
        () => ({
          kind: 'media',
          id: props.m.id,
          ids: selected() ? ui.mediaSelection.filter((id) => project.media[id]) : [props.m.id],
        }),
        () => !selected() && setUi('mediaSelection', [props.m.id]),
      )}
      onClick={(e) => {
        e.stopPropagation();
        clickMedia(e, props.m.id, props.order);
      }}
      onDblClick={() => addNow(props.m)}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.target !== e.currentTarget) return;
        e.preventDefault();
        e.stopPropagation();
        addNow(props.m);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!selected()) setUi('mediaSelection', [props.m.id]);
        setMenu({ x: e.clientX, y: e.clientY, items: mediaMenu(props.m, () => setInfo(true)) });
      }}
    >
      <div class={`thumb wide ${isAudio(props.m) ? 'audio-thumb' : ''}`}>
        <Picture m={props.m} />
        <Show when={props.m.label}>{(c) => <span class="label-bar" style={{ background: c() }} />}</Show>
        <Show when={!props.list}>
          <Show when={selected()}>
            <span class="sel-check" aria-hidden="true">
              <Icon name="Check" size={11} />
            </span>
          </Show>
          <Show when={isMediaUsed(props.m.id)}>
            <span class="badge-tl">{t('Added')}</span>
          </Show>
          <Show when={previewing()}>
            <span class="badge-bl preview">
              <Icon name="Eye" size={10} /> {t('Source')}
            </span>
          </Show>
          <Show when={props.m.info.duration > 0}>
            <span
              class="badge-tr mono"
              classList={{ marked: !!props.m.marks }}
              title={props.m.marks ? t('Only the marked part is added') : undefined}
            >
              {formatShort(props.m.marks?.duration ?? props.m.info.duration)}
            </span>
          </Show>
          {addButton()}
        </Show>
        <Show when={props.m.status !== 'ok'}>
          <span class="badge-bl warn" title={t('File is missing')}>
            <Icon name="TriangleAlert" size={13} />
          </span>
        </Show>
      </div>
      <div class="name">{props.m.name}</div>
      <Show when={props.list}>
        <span class="muted mono">{props.m.info.duration ? formatShort(props.m.info.duration) : ''}</span>
        <span class="muted">{props.m.info.width ? ltr(`${props.m.info.width}×${props.m.info.height}`) : ''}</span>
        <span class="muted">{props.m.info.fileSize ? bytes(props.m.info.fileSize) : ''}</span>
        <span class="used" title={isMediaUsed(props.m.id) ? t('Used on the timeline') : ''}>
          {isMediaUsed(props.m.id) ? '●' : ''}
        </span>
        {addButton()}
      </Show>
      <Show when={menu()}>
        {(mm) => <Menu x={mm().x} y={mm().y} items={mm().items} onClose={() => setMenu(null)} />}
      </Show>
      <Show when={info()}>
        <Info m={props.m} onClose={() => setInfo(false)} />
      </Show>
    </div>
  );
}

/** A named part of a file. */
function SubclipCard(props: { m: MediaAsset; s: Subclip }): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const add = (): void => void A.addMedia(props.m, undefined, undefined, props.s.range);
  return (
    <div
      class="subclip"
      role="option"
      aria-selected={false}
      tabIndex={0}
      title={t('{name}, part of {name2}', { name: props.s.name, name2: props.m.name })}
      onPointerDown={dragItem(() => ({ kind: 'media', id: props.m.id, part: props.s.range }))}
      onClick={(e) => {
        e.stopPropagation();
        openSource(props.m, props.s.range.start);
      }}
      onDblClick={add}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.target !== e.currentTarget) return;
        e.preventDefault();
        e.stopPropagation();
        add();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <Icon name="Scissors" size={12} />
      <span class="name">{props.s.name}</span>
      <span class="muted mono">{formatShort(props.s.range.duration)}</span>
      <button
        class="icon-btn"
        aria-label={t('Add {name} to timeline', { name: props.s.name })}
        onClick={(e) => (e.stopPropagation(), add())}
      >
        <Icon name="Plus" size={13} />
      </button>
      <Show when={menu()}>
        {(at) => (
          <Menu
            x={at().x}
            y={at().y}
            onClose={() => setMenu(null)}
            items={[
              { label: t('Add to timeline'), action: add },
              { label: t('Show in the player'), action: () => openSource(props.m, props.s.range.start) },
              { label: t('Mark this part'), action: () => void setMarks(props.m, props.s.range) },
              { separator: true },
              { label: t('Rename…'), action: () => void renameSubclip(props.m, props.s) },
              { label: t('Remove'), action: () => void removeSubclip(props.m, props.s) },
            ]}
          />
        )}
      </Show>
    </div>
  );
}

/** A folder: opens with a click, takes files that are dropped on it. */
function FolderCard(props: { bin: Bin | null; name: string; up?: boolean }): JSX.Element {
  let el!: HTMLDivElement;
  const [over, setOver] = createSignal(false);
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const count = (): number => Object.values(project.media).filter((m) => m.bin === props.bin?.id).length;
  onMount(() =>
    onCleanup(
      registerZone({
        el,
        over: (p) => {
          setOver(p.kind === 'media');
          return false;
        },
        leave: () => setOver(false),
        drop: (p) => {
          setOver(false);
          if (p.kind === 'media') void moveToBin(p.ids ?? [p.id], props.bin?.id ?? null);
        },
      }),
    ),
  );
  return (
    <div
      ref={el}
      class={`folder ${over() ? 'over' : ''}`}
      role="button"
      tabIndex={0}
      title={props.name}
      onClick={() => goBin(props.bin?.id ?? null)}
      onKeyDown={(e) => {
        if (e.key !== 'Enter') return;
        e.preventDefault();
        e.stopPropagation();
        goBin(props.bin?.id ?? null);
      }}
      onContextMenu={(e) => {
        if (!props.bin || props.up) return;
        e.preventDefault();
        e.stopPropagation();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <Icon name={props.up ? 'CornerLeftUp' : 'Folder'} size={16} />
      <span class="name">{props.name}</span>
      <Show when={!props.up}>
        <span class="muted">{count() || ''}</span>
      </Show>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            items={[
              { label: t('Open'), action: () => goBin(props.bin?.id ?? null) },
              { label: t('Rename…'), action: () => props.bin && void renameBin(props.bin) },
              { label: t('Remove folder, keep files'), action: () => props.bin && void removeBin(props.bin) },
            ]}
            onClose={() => setMenu(null)}
          />
        )}
      </Show>
    </div>
  );
}

function ImportButton(): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  return (
    <div class="split-btn">
      <button class="btn" onClick={() => void A.pickAndImportMedia()}>
        <Icon name="CirclePlus" size={14} /> {t('Import')}
      </button>
      <button
        class="btn caret"
        aria-label={t('More ways to import')}
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          setMenu({ x: r.left, y: r.bottom + 4 });
        }}
      >
        <Icon name="ChevronDown" size={13} />
      </button>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            onClose={() => setMenu(null)}
            items={[
              { label: t('Files…'), action: () => void A.pickAndImportMedia() },
              { label: t('Folder with its folders…'), action: () => void A.importFolder() },
              { label: t('Numbered pictures as a video…'), action: () => void A.importSequence() },
            ]}
          />
        )}
      </Show>
    </div>
  );
}

export function MediaTab(): JSX.Element {
  const [q, setQ] = createSignal('');
  const [filter, setFilter] = createSignal('all');
  const list = createMemo(() => shownMedia(q(), filter()));
  const order = createMemo(() => list().map((m) => m.id));
  const asList = (): boolean => pref('media.view', 'grid') === 'list';
  const down = (): boolean => pref('media.down', '') === '1';
  const labels = createMemo(() =>
    LABEL_COLORS.filter((c) => Object.values(project.media).some((m) => m.label === c.value)),
  );
  const browsing = (): boolean => !q().trim() && filter() === 'all';
  const path = createMemo(crumbs);
  const folders = createMemo(() => (browsing() ? childrenOf(openBin()) : []));
  return (
    <div class="tab-body">
      <div class="tab-content">
        <Switch>
          <Match when={!project.mediaOrder.length && !project.bins.length}>
            <button class="dropzone" onClick={() => void A.pickAndImportMedia()}>
              <span class="plus">
                <Icon name="Plus" size={18} />
              </span>
              <b>{t('Import')}</b>
              <span class="muted">{t('Videos, audios, and images')}</span>
            </button>
            <div class="atoolbar tight">
              <button class="btn sm" onClick={() => void A.importFolder()}>
                <Icon name="FolderInput" size={13} /> {t('Folder…')}
              </button>
              <button class="btn sm" onClick={() => void A.importSequence()}>
                <Icon name="Images" size={13} /> {t('Numbered pictures…')}
              </button>
            </div>
          </Match>
          <Match when={true}>
            <div class="atoolbar">
              <ImportButton />
              <Search value={q()} onInput={setQ} placeholder={t('Search media')} />
            </div>
            <div class="atoolbar tight">
              <select
                class="field sm"
                aria-label={t('Show')}
                value={filter()}
                onChange={(e) => setFilter(e.currentTarget.value)}
              >
                <For each={Object.entries(FILTERS)}>{([id, name]) => <option value={id}>{name}</option>}</For>
                <For each={labels()}>
                  {(c) => <option value={`label:${c.value}`}>{t('{name} label', { name: c.name })}</option>}
                </For>
              </select>
              <select
                class="field sm"
                aria-label={t('Sort by')}
                value={pref('media.sort', 'date')}
                onChange={(e) => setPref('media.sort', e.currentTarget.value)}
              >
                <For each={Object.entries(SORTS)}>{([id, name]) => <option value={id}>{name}</option>}</For>
              </select>
              <button
                class="icon-btn"
                aria-label={down() ? t('Sort ascending') : t('Sort descending')}
                title={t('Reverse the order')}
                onClick={() => setPref('media.down', down() ? '' : '1')}
              >
                <Icon name={down() ? 'ArrowDown' : 'ArrowUp'} size={14} />
              </button>
              <span class="grow" />
              <button
                class="icon-btn"
                aria-label={t('New folder')}
                title={t('New folder')}
                onClick={() => void newBin()}
              >
                <Icon name="FolderPlus" size={15} />
              </button>
              <button
                class="icon-btn"
                aria-label={asList() ? t('Show as grid') : t('Show as list')}
                title={asList() ? t('Show as grid') : t('Show as list')}
                onClick={() => setPref('media.view', asList() ? 'grid' : 'list')}
              >
                <Icon name={asList() ? 'LayoutGrid' : 'List'} size={15} />
              </button>
            </div>
            <Show when={browsing() && path().length}>
              <nav class="crumbs" aria-label={t('Folder')}>
                <button onClick={() => goBin(null)}>{t('All media')}</button>
                <For each={path()}>
                  {(b) => (
                    <>
                      <Icon name="ChevronRight" size={12} class="flip" />
                      <button onClick={() => goBin(b.id)}>{b.name}</button>
                    </>
                  )}
                </For>
              </nav>
            </Show>
            <Show when={Object.values(project.media).some((m) => m.status !== 'ok')}>
              <div class="offline-note">
                <span>{t('Some files are missing.')}</span>
                <button class="btn sm" onClick={() => setUi('dialog', 'relink')}>
                  {t('Find them…')}
                </button>
              </div>
            </Show>
            <Show when={folders().length || (browsing() && path().length)}>
              <div class="folders">
                <Show when={browsing() && path().length}>
                  <FolderCard up name={path().at(-2)?.name ?? t('All media')} bin={path().at(-2) ?? null} />
                </Show>
                <For each={folders()}>{(b) => <FolderCard bin={b} name={b.name} />}</For>
              </div>
            </Show>
            <div
              class={asList() ? 'media-list' : 'grid-cards wide'}
              role="listbox"
              aria-label={t('Media')}
              aria-multiselectable="true"
              onClick={(e) => e.target === e.currentTarget && clearMedia()}
            >
              <For each={list()}>
                {(m) => (
                  <>
                    <MediaCard m={m} order={order()} list={asList()} />
                    <For each={m.subclips}>{(s) => <SubclipCard m={m} s={s} />}</For>
                  </>
                )}
              </For>
            </div>
            <Show when={!list().length}>
              <div class="empty-note muted">
                {browsing() ? t('This folder is empty. Drag files onto it, or import some.') : t('No file matches.')}
              </div>
            </Show>
            <Show when={ui.mediaSelection.length > 1}>
              <div class="sel-bar">
                <span>{t('{n} selected', { n: ui.mediaSelection.length })}</span>
                <button class="btn sm" onClick={() => void A.addMediaSelection()}>
                  <Icon name="Plus" size={13} /> {t('Add to timeline')}
                </button>
                <button class="btn sm ghost" onClick={clearMedia}>
                  {t('Clear')}
                </button>
              </div>
            </Show>
          </Match>
        </Switch>
      </div>
    </div>
  );
}
