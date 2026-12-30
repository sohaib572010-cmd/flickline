// The body of a tab: categories on the left, search and items on the right.
import { For, Show, type JSX } from 'solid-js';
import { emptyText, Search, SubNav, useItems, type Item, type NavItem } from './common';

export function ItemBrowser<T extends Item>(props: {
  items: T[];
  placeholder: string;
  gridClass?: string;
  /** Category that is open first. */
  first?: string | undefined;
  /** Categories that are there even when they are empty. */
  extra?: string[];
  /** Entries of the list that show a page of their own. */
  pages?: (NavItem & { page: () => JSX.Element })[];
  /** Above the items of a category. */
  head?: (cat: string) => JSX.Element;
  empty?: (cat: string) => string | undefined;
  children: (item: T) => JSX.Element;
}): JSX.Element {
  const s = useItems(
    () => props.items,
    () => props.extra ?? [],
    // eslint-disable-next-line solid/reactivity -- only the start value
    props.first,
  );
  const page = (): (NavItem & { page: () => JSX.Element }) | undefined =>
    s.query().trim() ? undefined : props.pages?.find((p) => p.id === s.cat());
  return (
    <div class="tab-body">
      <SubNav
        items={[...s.nav(), ...(props.pages ?? [])]}
        value={s.query().trim() ? '' : s.cat()}
        onChange={s.setCat}
      />
      <div class="tab-content">
        <Show
          when={page()}
          keyed
          fallback={
            <>
              <div class="atoolbar">
                <Search value={s.query()} onInput={s.setQuery} placeholder={props.placeholder} />
              </div>
              {props.head?.(s.query().trim() ? '' : s.cat())}
              <div class="section-label">{s.title()}</div>
              <div class={`grid-cards ${props.gridClass ?? ''}`}>
                <For each={s.shown()}>{(it) => props.children(it)}</For>
              </div>
              <Show when={!s.shown().length}>
                <div class="empty-note muted">
                  {(s.query().trim() ? undefined : props.empty?.(s.cat())) ?? emptyText(s.query(), s.title())}
                </div>
              </Show>
            </>
          }
        >
          {(p) => p.page()}
        </Show>
      </div>
    </div>
  );
}
