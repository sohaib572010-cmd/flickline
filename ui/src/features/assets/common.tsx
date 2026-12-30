// Parts shared by the tabs of the asset panel: categories, search and the grid
// of items with favourites, recent ones, hover preview and dragging.
import { For, Show, createMemo, createSignal, onCleanup, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { dragItem, type DragKind } from '../../core/dnd';
import { endHover, startHover } from '../../core/hoverPreview';
import { t } from '../../core/i18n';
import { isFavourite, keyOf, library, noteUsed, toggleFavourite } from '../../core/library';

export interface NavItem {
  id: string;
  label: string;
  group?: boolean;
}

export function SubNav(props: { items: NavItem[]; value: string; onChange: (id: string) => void }): JSX.Element {
  return (
    <div class="subnav" role="tablist" aria-orientation="vertical">
      <For each={props.items}>
        {(it) => (
          <Show when={!it.group} fallback={<div class="group">{it.label}</div>}>
            <button
              role="tab"
              aria-selected={props.value === it.id}
              class={props.value === it.id ? 'active' : ''}
              title={it.label}
              onClick={() => props.onChange(it.id)}
            >
              {it.label}
            </button>
          </Show>
        )}
      </For>
    </div>
  );
}

export function Search(props: { value: string; onInput: (v: string) => void; placeholder: string }): JSX.Element {
  return (
    <div class="asearch">
      <Icon name="Search" size={14} />
      <input
        placeholder={props.placeholder}
        aria-label={props.placeholder}
        value={props.value}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === 'Escape') props.onInput('');
        }}
      />
      <Show when={props.value}>
        <button aria-label={t('Clear')} onClick={() => props.onInput('')}>
          <Icon name="X" size={13} />
        </button>
      </Show>
    </div>
  );
}

/** Every word of the query occurs in one of the texts. */
export function matches(query: string, ...texts: (string | undefined)[]): boolean {
  const hay = texts.join(' ').toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((w) => hay.includes(w));
}

export interface Item {
  kind: DragKind;
  id: string;
  name: string;
  category: string;
  /** Further words to find it by. */
  words?: string | undefined;
}

const FAV = '★';
const RECENT = '⏱';

/** The items of a category, or the hits of a search over all of them. */
export function useItems<T extends Item>(
  items: () => T[],
  extra: () => string[] = () => [],
  first?: string,
): {
  nav: () => NavItem[];
  cat: () => string;
  setCat: (c: string) => void;
  query: () => string;
  setQuery: (q: string) => void;
  shown: () => T[];
  title: () => string;
} {
  const cats = createMemo(() => [...new Set([...items().map((i) => i.category), ...extra()])]);
  const [cat, setCat] = createSignal(first ?? cats()[0] ?? FAV);
  const [query, setQuery] = createSignal('');
  const byKey = createMemo(() => new Map(items().map((i) => [keyOf(i.kind, i.id), i])));
  const pick = (keys: string[]): T[] => keys.flatMap((k) => byKey().get(k) ?? []);
  return {
    nav: () => [
      { id: FAV, label: t('Favorites') },
      { id: RECENT, label: t('Recent') },
      ...cats().map((c) => ({ id: c, label: c })),
    ],
    cat,
    setCat: (c) => {
      setCat(c);
      setQuery('');
    },
    query,
    setQuery,
    shown: createMemo(() => {
      const q = query().trim();
      if (q) return items().filter((i) => matches(q, i.name, i.category, i.words));
      if (cat() === FAV) return pick(library.favourites);
      if (cat() === RECENT) return pick(library.recent);
      return items().filter((i) => i.category === cat());
    }),
    title: () =>
      query().trim() ? t('Results') : cat() === FAV ? t('Favorites') : cat() === RECENT ? t('Recently used') : cat(),
  };
}

export function emptyText(query: string, title: string): string {
  if (query.trim()) return t('Nothing matches “{trim}”.', { trim: query.trim() });
  if (title === 'Favorites') return t('Click the star on an item to keep it here.');
  if (title === 'Recently used') return t('What you use appears here.');
  return t('Nothing here yet.');
}

export function Star(props: { item: string; name: string }): JSX.Element {
  return (
    <button
      class={`star ${isFavourite(props.item) ? 'on' : ''}`}
      aria-label={
        isFavourite(props.item)
          ? t('Remove {name} from favorites', { name: props.name })
          : t('Add {name} to favorites', { name: props.name })
      }
      aria-pressed={isFavourite(props.item)}
      onClick={(e) => {
        e.stopPropagation();
        toggleFavourite(props.item);
      }}
    >
      <Icon name="Star" size={12} />
    </button>
  );
}

/** One item: click adds it, dragging places it, resting on it shows it. */
export function ItemCard(props: {
  item: Item;
  class?: string | undefined;
  thumbClass?: string | undefined;
  onAdd: () => void;
  menu?: MenuItem[] | undefined;
  noName?: boolean | undefined;
  children: JSX.Element;
}): JSX.Element {
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const key = (): string => keyOf(props.item.kind, props.item.id);
  const add = (): void => {
    endHover();
    noteUsed(key());
    props.onAdd();
  };
  onCleanup(endHover);
  return (
    <div
      class={`acard ${props.class ?? ''}`}
      role="button"
      tabIndex={0}
      aria-label={t('Add {name}', { name: props.item.name })}
      title={props.item.name}
      onPointerDown={dragItem(() => ({ kind: props.item.kind, id: props.item.id }), endHover)}
      onPointerEnter={(e) => {
        if (!e.buttons) startHover({ kind: props.item.kind, id: props.item.id });
      }}
      onPointerLeave={endHover}
      onClick={add}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.target !== e.currentTarget) return;
        e.preventDefault();
        e.stopPropagation();
        add();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        endHover();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <div class={`thumb ${props.thumbClass ?? ''}`}>
        {props.children}
        <Star item={key()} name={props.item.name} />
        <span class="add" aria-hidden="true">
          <Icon name="Plus" size={13} />
        </span>
      </div>
      <Show when={!props.noName}>
        <div class="name">{props.item.name}</div>
      </Show>
      <Show when={menu()}>
        {(m) => (
          <Menu
            x={m().x}
            y={m().y}
            items={[
              { label: t('Add'), action: add },
              {
                label: isFavourite(key()) ? t('Remove from favorites') : t('Add to favorites'),
                action: () => toggleFavourite(key()),
              },
              ...(props.menu?.length ? [{ separator: true }, ...props.menu] : []),
            ]}
            onClose={() => setMenu(null)}
          />
        )}
      </Show>
    </div>
  );
}
