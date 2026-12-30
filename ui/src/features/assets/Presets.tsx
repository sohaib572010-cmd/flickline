// The user's own presets and templates: use, rename, sort into folders, share.
import { For, Show, createMemo, createSignal, type JSX } from 'solid-js';
import { askConfirm, askText } from '../../components/Prompt';
import { Icon, type IconName } from '../../components/Icon';
import * as A from '../../core/actions';
import { insertionOf } from '../../core/insert';
import { api } from '../../core/ipc';
import type { ClipKind } from '../../core/ipc/model';
import {
  addPreset,
  importPresets,
  isFavourite,
  keyOf,
  library,
  patchPreset,
  projectPresets,
  removePreset,
  type LibKind,
  type LibPreset,
} from '../../core/library';
import { toast } from '../../core/store/ui';
import { lookCss } from '../inspector/TextPanel';
import { t } from '../../core/i18n';
import { ItemCard, matches, Search } from './common';

const KIND_NAME: Record<LibKind, string> = {
  look: t('Looks'),
  text: t('Text styles'),
  grade: t('Color'),
  effects: t('Effects'),
  template: t('Templates'),
};
const KIND_ICON: Record<LibKind, IconName> = {
  look: 'Bookmark',
  text: 'Type',
  grade: 'SwatchBook',
  effects: 'Sparkles',
  template: 'Layers',
};

async function add(p: LibPreset): Promise<void> {
  if (p.kind === 'template') {
    const ins = insertionOf({ kind: 'preset', id: p.id });
    if (ins) await A.insertClips(ins);
  } else await A.applyPreset(p.id);
}

async function share(name: string, list: LibPreset[]): Promise<void> {
  try {
    const path = await api().exportPresets(name, JSON.parse(JSON.stringify(list)));
    if (path) toast(t('Saved to {path}', { path }));
  } catch (e) {
    toast(String(e), 'error');
  }
}

async function load(): Promise<void> {
  try {
    const list = await api().importPresets();
    if (list === null) return;
    const n = importPresets(list);
    toast(n ? t('Added {n} presets', { n }) : t('There are no presets in that file'), n ? 'info' : 'error');
  } catch (e) {
    toast(String(e), 'error');
  }
}

function Card(props: { p: LibPreset; own: boolean }): JSX.Element {
  const style = (): JSX.CSSProperties | null => {
    const k = props.p.data as ClipKind;
    return k.type === 'text' ? lookCss(k.style) : null;
  };
  const rename = async (): Promise<void> => {
    const name = (await askText(t('Rename preset'), props.p.name, { ok: t('Rename') }))?.trim();
    if (name) patchPreset(props.p.id, { name });
  };
  const move = async (): Promise<void> => {
    const f = await askText(t('Folder'), props.p.folder ?? '', {
      label: t('Folder name (empty: none)'),
      ok: t('Move'),
    });
    if (f !== null) patchPreset(props.p.id, { folder: f.trim() || undefined });
  };
  const remove = async (): Promise<void> => {
    if (
      await askConfirm(t('Delete preset'), t('Delete “{name}”?', { name: props.p.name }), {
        ok: t('Delete'),
        danger: true,
      })
    )
      removePreset(props.p.id);
  };
  return (
    <ItemCard
      item={{ kind: 'preset', id: props.p.id, name: props.p.name, category: props.p.folder ?? '' }}
      class="fx-card"
      thumbClass="fx-thumb"
      onAdd={() => void add(props.p)}
      menu={
        props.own
          ? [
              { label: t('Rename…'), action: () => void rename() },
              { label: t('Move to folder…'), action: () => void move() },
              { label: t('Export…'), action: () => void share(props.p.name, [props.p]) },
              { label: t('Delete…'), action: () => void remove() },
            ]
          : [
              {
                label: t('Copy to my presets'),
                action: () =>
                  addPreset({ name: props.p.name, kind: props.p.kind, data: JSON.parse(JSON.stringify(props.p.data)) }),
              },
              { label: t('Delete…'), action: () => void A.run({ type: 'removePreset', id: props.p.id }) },
            ]
      }
    >
      <Show
        when={props.p.thumb}
        fallback={
          <Show when={style()} fallback={<Icon name={KIND_ICON[props.p.kind]} size={18} />}>
            {(s) => <span style={{ ...s(), 'font-size': '20px' }}>{t('Abc')}</span>}
          </Show>
        }
      >
        {(src) => <img src={src()} alt="" draggable={false} />}
      </Show>
    </ItemCard>
  );
}

export function PresetsPage(props: { kinds: LibKind[]; hint: string }): JSX.Element {
  const [q, setQ] = createSignal('');
  const starred = (p: LibPreset): number => (isFavourite(keyOf('preset', p.id)) ? 0 : 1);
  const list = createMemo(() =>
    library.presets
      .filter((p) => props.kinds.includes(p.kind) && (!q().trim() || matches(q(), p.name, p.folder, KIND_NAME[p.kind])))
      .sort((a, b) => starred(a) - starred(b)),
  );
  const inProject = createMemo(() => (q().trim() ? [] : projectPresets().filter((p) => props.kinds.includes(p.kind))));
  /** Folders first, then the rest by kind. */
  const groups = createMemo(() => {
    const folders = [...new Set(list().flatMap((p) => p.folder ?? []))].sort((a, b) => a.localeCompare(b));
    return [
      ...folders.map((f) => ({ title: f, items: list().filter((p) => p.folder === f) })),
      ...props.kinds.map((k) => ({ title: KIND_NAME[k], items: list().filter((p) => !p.folder && p.kind === k) })),
    ].filter((g) => g.items.length);
  });
  return (
    <>
      <div class="atoolbar">
        <Search value={q()} onInput={setQ} placeholder={t('Search presets')} />
        <button
          class="icon-btn"
          aria-label={t('Import presets')}
          title={t('Import presets (.flpreset)')}
          onClick={() => void load()}
        >
          <Icon name="Download" size={15} />
        </button>
        <button
          class="icon-btn"
          aria-label={t('Export presets')}
          title={t('Export all of these (.flpreset)')}
          disabled={!list().length}
          onClick={() => void share(t('My presets'), list())}
        >
          <Icon name="Upload" size={15} />
        </button>
      </div>
      <For each={groups()}>
        {(g) => (
          <>
            <div class="section-label">{g.title}</div>
            <div class="grid-cards fx-grid">
              <For each={g.items}>{(p) => <Card p={p} own />}</For>
            </div>
          </>
        )}
      </For>
      <Show when={inProject().length}>
        <div class="section-label">{t('In this project')}</div>
        <div class="grid-cards fx-grid">
          <For each={inProject()}>{(p) => <Card p={p} own={false} />}</For>
        </div>
      </Show>
      <Show when={!groups().length && !inProject().length}>
        <div class="empty-note muted">
          {q().trim() ? t('Nothing matches “{trim}”.', { trim: q().trim() }) : props.hint}
        </div>
      </Show>
    </>
  );
}
