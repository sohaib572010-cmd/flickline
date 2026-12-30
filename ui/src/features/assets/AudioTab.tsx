import { For, Show, createMemo, createSignal, onCleanup, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import * as A from '../../core/actions';
import { catalog, type SfxAsset } from '../../core/catalog';
import { dragItem } from '../../core/dnd';
import type { MediaAsset } from '../../core/ipc/model';
import { keyOf, noteUsed } from '../../core/library';
import { loadingSfxId, playingSfxId, stopSfxPreview, toggleSfxPreview } from '../../core/sfxPreview';
import { project } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { emptyText, matches, Search, Star, SubNav, useItems, type Item } from './common';
import { t } from '../../core/i18n';
import { clickMedia } from './media';

const duration = (secs: number): string => (secs < 1 ? `${Math.round(secs * 1000)} ms` : `${secs.toFixed(1)} s`);

function MediaRow(props: { m: MediaAsset; order: string[]; icon: IconName }): JSX.Element {
  const previewing = (): boolean => ui.sourcePreviewId === props.m.id;
  const add = (): void => void A.addMedia(props.m, { type: 'auto' });
  return (
    <div
      class="arow"
      classList={{ selected: ui.mediaSelection.includes(props.m.id), previewing: previewing() }}
      title={t('Click to listen, double-click or drag to add')}
      onPointerDown={dragItem(() => ({ kind: 'media', id: props.m.id }))}
      onClick={(e) => clickMedia(e, props.m.id, props.order)}
      onDblClick={() => {
        setUi('sourcePreviewId', null);
        add();
      }}
    >
      <span class="cov">
        <Icon name={previewing() ? 'Volume2' : props.icon} size={16} />
      </span>
      <div class="meta">
        <b>{props.m.name}</b>
        <span class="muted mono">{formatShort(props.m.info.duration)}</span>
      </div>
      <button
        class="icon-btn"
        aria-label={t('Add {name}', { name: props.m.name })}
        onClick={(e) => (e.stopPropagation(), add())}
      >
        <Icon name="Plus" size={15} />
      </button>
    </div>
  );
}

type SfxItem = Item & { sfx: SfxAsset };
const SFX: SfxItem[] = catalog.sfx.map((s) => ({
  kind: 'sfx',
  id: s.file,
  name: s.name,
  category: s.category,
  sfx: s,
}));

function SfxRow(props: { it: SfxItem }): JSX.Element {
  const s = (): SfxAsset => props.it.sfx;
  const isPlaying = (): boolean => playingSfxId() === s().id;
  const add = (): void => {
    noteUsed(keyOf('sfx', s().file));
    void A.addSfx(s().file);
  };
  const listen = (): void => void toggleSfxPreview(s().id, s().file);
  return (
    <div
      class="arow sfx-row"
      classList={{ playing: isPlaying() }}
      title={t('Click to listen, double-click or drag to add')}
      onPointerDown={dragItem(() => ({ kind: 'sfx', id: s().file }))}
      onClick={listen}
      onDblClick={add}
    >
      <button
        class={`cov sfx-play ${isPlaying() ? 'playing' : ''}`}
        aria-label={isPlaying() ? t('Stop {name}', { name: s().name }) : t('Listen to {name}', { name: s().name })}
        onClick={(e) => (e.stopPropagation(), listen())}
      >
        <Icon name={isPlaying() ? 'Square' : loadingSfxId() === s().id ? 'Loader2' : 'Play'} size={14} />
      </button>
      <div class="meta">
        <b>{s().name}</b>
        <span class="muted">
          {s().category} · <span class="mono">{duration(s().duration)}</span>
        </span>
      </div>
      <Star item={keyOf('sfx', s().file)} name={s().name} />
      <button
        class="icon-btn"
        aria-label={t('Add {name}', { name: s().name })}
        onClick={(e) => (e.stopPropagation(), add())}
      >
        <Icon name="Plus" size={15} />
      </button>
    </div>
  );
}

export function AudioTab(): JSX.Element {
  const s = useItems(() => SFX);
  const [page, setPage] = createSignal('music');
  onCleanup(stopSfxPreview);
  const audio = createMemo(() =>
    project.mediaOrder
      .flatMap((id) => project.media[id] ?? [])
      .filter((m) => m.kind === 'audio' && (!s.query().trim() || matches(s.query(), m.name))),
  );
  const isRecording = (m: MediaAsset): boolean => m.name.startsWith('voiceover_');
  const mine = createMemo(() => audio().filter((m) => isRecording(m) === (page() === 'rec')));
  const searching = (): boolean => !!s.query().trim();
  const videos = createMemo(() =>
    ui.mediaSelection.flatMap((id) => {
      const m = project.media[id];
      return m?.kind === 'video' && m.info.hasAudio ? [m] : [];
    }),
  );
  return (
    <div class="tab-body">
      <SubNav
        items={[
          { id: 'music', label: t('My audio') },
          { id: 'rec', label: t('Recordings') },
          { id: 'g', label: t('Sound effects'), group: true },
          ...s.nav().map((n) => ({ ...n, id: `s:${n.id}` })),
        ]}
        value={searching() ? '' : page()}
        onChange={(v) => {
          stopSfxPreview();
          s.setCat(v.slice(2));
          setPage(v);
        }}
      />
      <div class="tab-content">
        <div class="atoolbar">
          <Search value={s.query()} onInput={s.setQuery} placeholder={t('Search sounds')} />
        </div>
        <Show
          when={searching() || page().startsWith('s:')}
          fallback={
            <>
              <div class="atoolbar">
                <Show
                  when={page() === 'rec'}
                  fallback={
                    <>
                      <button class="btn" onClick={() => void A.pickAndImportMedia()}>
                        <Icon name="CirclePlus" size={14} /> {t('Import audio')}
                      </button>
                      <button
                        class="btn"
                        title={t('Takes the sound out of the selected clip, or of the video selected in the media bin')}
                        disabled={!videos().length && !A.selectedClips().some((c) => c.kind.type === 'media')}
                        onClick={() =>
                          void (A.selectedClips().some((c) => c.kind.type === 'media')
                            ? A.separateAudio()
                            : A.extractAudio(videos()[0]?.id))
                        }
                      >
                        <Icon name="AudioLines" size={14} /> {t('Extract audio')}
                      </button>
                    </>
                  }
                >
                  <button class="btn primary" onClick={() => setUi('dialog', 'record')}>
                    <Icon name="Mic" size={14} /> {t('Record voice-over')}
                  </button>
                </Show>
              </div>
              <div class="list">
                <For each={mine()}>
                  {(m) => <MediaRow m={m} order={mine().map((x) => x.id)} icon={page() === 'rec' ? 'Mic' : 'Music'} />}
                </For>
              </div>
              <Show when={!mine().length}>
                <div class="empty-note muted">
                  {page() === 'rec'
                    ? t('Your voice-over recordings appear here.')
                    : t('Audio files you import appear here.')}
                </div>
              </Show>
            </>
          }
        >
          <div class="section-label">{s.title()}</div>
          <div class="list">
            <Show when={searching()}>
              <For each={audio()}>
                {(m) => <MediaRow m={m} order={audio().map((x) => x.id)} icon={isRecording(m) ? 'Mic' : 'Music'} />}
              </For>
            </Show>
            <For each={s.shown()}>{(it) => <SfxRow it={it} />}</For>
          </div>
          <Show when={!s.shown().length && !(searching() && audio().length)}>
            <div class="empty-note muted">{emptyText(s.query(), s.title())}</div>
          </Show>
        </Show>
      </div>
    </div>
  );
}
