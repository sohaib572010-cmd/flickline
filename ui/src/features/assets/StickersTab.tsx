import { Show, createMemo, createResource, type JSX } from 'solid-js';
import { askConfirm, askText } from '../../components/Prompt';
import { Icon } from '../../components/Icon';
import * as A from '../../core/actions';
import { catalog } from '../../core/catalog';
import { SHAPES } from '../../core/clips';
import names from '../../core/emojiNames.json';
import { api } from '../../core/ipc';
import { forgetItem, keyOf, library, noteSticker } from '../../core/library';
import { toast } from '../../core/store/ui';
import { ItemBrowser } from './Browser';
import { t } from '../../core/i18n';
import { ItemCard, type Item } from './common';

type StickerItem = Item & { glyph?: string; animated?: boolean; src?: string };

const SHAPE = t('Shapes');
const IMPORTED = t('Imported');

const BUILT_IN: StickerItem[] = [
  ...SHAPES.map((s): StickerItem => ({ kind: 'shape', id: s.id, name: s.name, category: SHAPE })),
  ...catalog.stickers.map((s): StickerItem => {
    const name = (names as Record<string, string>)[s.glyph] ?? s.glyph;
    return { kind: 'sticker', id: s.id, name, category: s.category, glyph: s.glyph, animated: !!s.animation };
  }),
];

const star = (n: number, inner: number): string =>
  Array.from({ length: n * 2 }, (_, i) => {
    const r = i % 2 ? inner : 11;
    const a = (i * Math.PI) / n - Math.PI / 2;
    return `${12 + r * Math.cos(a)},${12 + r * Math.sin(a)}`;
  }).join(' ');

function ShapeIcon(props: { id: string }): JSX.Element {
  const path = (): JSX.Element => {
    switch (props.id) {
      case 'rounded':
        return <rect x="2" y="2" width="20" height="20" rx="6" />;
      case 'ellipse':
        return <circle cx="12" cy="12" r="10" />;
      case 'triangle':
        return <polygon points="12,2 22,21 2,21" />;
      case 'hexagon':
        return <polygon points="12,1 21.5,6.5 21.5,17.5 12,23 2.5,17.5 2.5,6.5" />;
      case 'star':
        return <polygon points={star(5, 4.6)} />;
      case 'heart':
        return <path d="M12 21.5 3.2 12.6a5.6 5.6 0 0 1 0-7.9 5.6 5.6 0 0 1 7.9 0l.9.9.9-.9a5.6 5.6 0 0 1 7.9 7.9Z" />;
      case 'line':
        return <rect x="1" y="11" width="22" height="2.4" rx="1.2" />;
      case 'arrow':
        return <path d="M1 10.8h14V6l8 6-8 6v-4.8H1Z" />;
      case 'solid':
        return <rect x="0" y="4" width="24" height="16" fill="#38435a" />;
      case 'gradient':
        return (
          <>
            <defs>
              <linearGradient id="shape-grad" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0" stop-color="#17bfcc" />
                <stop offset="1" stop-color="#6b33d9" />
              </linearGradient>
            </defs>
            <rect x="0" y="4" width="24" height="16" fill="url(#shape-grad)" />
          </>
        );
      default:
        return <rect x="2" y="2" width="20" height="20" />;
    }
  };
  return (
    <svg viewBox="0 0 24 24" width="32" height="32" fill="currentColor" aria-hidden="true">
      {path()}
    </svg>
  );
}

export function StickersTab(): JSX.Element {
  const [custom, { refetch }] = createResource(() => api().listCustomStickers());
  const items = createMemo(() => [
    ...BUILT_IN,
    ...(custom() ?? []).map((s): StickerItem => {
      const note = library.stickers[s.id];
      return {
        kind: 'sticker',
        id: s.id,
        name: note?.name ?? s.name,
        category: note?.folder ?? IMPORTED,
        words: IMPORTED,
        src: s.path,
      };
    }),
  ]);
  const load = async (): Promise<void> => {
    try {
      const added = await api().importStickers();
      if (!added.length) return;
      await refetch();
      toast(t('Imported {n} stickers', { n: added.length }));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const rename = async (it: Item): Promise<void> => {
    const name = (await askText(t('Rename sticker'), it.name, { ok: t('Rename') }))?.trim();
    if (name) noteSticker(it.id, { name });
  };
  const move = async (it: Item): Promise<void> => {
    const f = await askText(t('Folder'), it.category === IMPORTED ? '' : it.category, {
      label: t('Folder name (empty: Imported)'),
      ok: t('Move'),
    });
    if (f !== null) noteSticker(it.id, { folder: f.trim() || undefined });
  };
  const remove = async (it: Item): Promise<void> => {
    if (
      !(await askConfirm(
        t('Delete sticker'),
        t('Delete “{name}”? It disappears from all projects that use it.', { name: it.name }),
        {
          ok: t('Delete'),
          danger: true,
        },
      ))
    )
      return;
    try {
      await api().deleteCustomAsset(it.id);
      forgetItem(keyOf('sticker', it.id));
      await refetch();
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <ItemBrowser
      items={items()}
      first={catalog.stickers[0]?.category}
      extra={[IMPORTED]}
      placeholder={t('Search stickers and shapes')}
      gridClass="small"
      empty={(c) => (c === IMPORTED ? t('Import PNG, SVG, GIF or WebP pictures as stickers.') : undefined)}
      head={(c) => (
        <Show when={c === IMPORTED}>
          <div class="atoolbar">
            <button class="btn" onClick={() => void load()}>
              <Icon name="CirclePlus" size={14} /> {t('Import stickers')}
            </button>
          </div>
        </Show>
      )}
    >
      {(it) => (
        <ItemCard
          item={it}
          thumbClass={`sticker ${it.animated ? 'animated' : ''}`}
          noName={!it.src && it.kind !== 'shape'}
          onAdd={() => void (it.kind === 'shape' ? A.addShape(it.id) : A.addSticker(it.id))}
          menu={
            it.src
              ? [
                  { label: t('Rename…'), action: () => void rename(it) },
                  { label: t('Move to folder…'), action: () => void move(it) },
                  { label: t('Delete…'), action: () => void remove(it) },
                ]
              : undefined
          }
        >
          <Show when={it.src} fallback={it.glyph ? <span>{it.glyph}</span> : <ShapeIcon id={it.id} />}>
            {(src) => <img src={src()} alt="" draggable={false} class="fit" />}
          </Show>
        </ItemCard>
      )}
    </ItemBrowser>
  );
}
