// Effects, transitions, filters and adjustment layers.
import { Show, createMemo, createResource, createSignal, type JSX } from 'solid-js';
import { askConfirm } from '../../components/Prompt';
import type { MenuItem } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import * as A from '../../core/actions';
import { catalog } from '../../core/catalog';
import { api } from '../../core/ipc';
import { shortcutLabel } from '../../core/commands/registry';
import { defaultTransition, forgetItem, keyOf, setDefaultTransition } from '../../core/library';
import { toast } from '../../core/store/ui';
import { ItemBrowser } from './Browser';
import { ItemCard, type Item } from './common';
import { t } from '../../core/i18n';
import { PresetsPage } from './Presets';

type FxKind = 'effect' | 'transition' | 'filter';

const ICON: Record<FxKind, IconName> = { effect: 'Sparkles', transition: 'ArrowLeftRight', filter: 'SwatchBook' };

/** Tile with a thumbnail rendered by the engine. */
function FxCard(props: {
  item: Item;
  badge?: string | undefined;
  onAdd: () => void;
  onDelete?: (() => void) | undefined;
  menu?: MenuItem[] | undefined;
}): JSX.Element {
  const [failed, setFailed] = createSignal(false);
  const kind = (): FxKind => props.item.kind as FxKind;
  const src = (): string | null => (failed() ? null : api().fxThumbUrl(kind(), props.item.id));
  return (
    <ItemCard
      item={props.item}
      class="fx-card"
      thumbClass="fx-thumb"
      onAdd={() => props.onAdd()}
      menu={props.menu ?? (props.onDelete && [{ label: t('Delete…'), action: () => props.onDelete?.() }])}
    >
      <Show when={src()} fallback={<Icon name={ICON[kind()]} size={18} />}>
        {(u) => <img src={u()} alt="" loading="lazy" draggable={false} onError={() => setFailed(true)} />}
      </Show>
      <Show when={props.badge}>
        <span class="badge-tl">{props.badge}</span>
      </Show>
    </ItemCard>
  );
}

const itemsOf = (kind: FxKind, list: readonly { id: string; name: string; category: string }[]): Item[] =>
  list.map((x) => ({ kind, id: x.id, name: x.name, category: x.category }));

const EFFECTS = itemsOf('effect', catalog.effects);
const TRANSITIONS = itemsOf('transition', catalog.transitions);
const FILTERS = itemsOf('filter', catalog.filters);

export function EffectsTab(): JSX.Element {
  return (
    <ItemBrowser
      items={EFFECTS}
      first={EFFECTS[0]?.category}
      placeholder={t('Search effects')}
      gridClass="fx-grid"
      pages={[
        {
          id: 'mine',
          label: t('My presets'),
          page: () => (
            <PresetsPage
              kinds={['look', 'effects']}
              hint={t(
                'Right-click a clip on the timeline and choose “Save as preset” to keep its look or its effects.',
              )}
            />
          ),
        },
      ]}
    >
      {(it) => <FxCard item={it} onAdd={() => void A.applyEffect(it.id)} />}
    </ItemBrowser>
  );
}

export function TransitionsTab(): JSX.Element {
  return (
    <ItemBrowser
      items={TRANSITIONS}
      first={TRANSITIONS[0]?.category}
      placeholder={t('Search transitions')}
      gridClass="fx-grid"
    >
      {(it) => (
        <FxCard
          item={it}
          badge={defaultTransition() === it.id ? t('Default') : undefined}
          onAdd={() => void A.addTransition(it.id)}
          menu={[
            {
              label: t('Use as default'),
              shortcut: shortcutLabel('clip.defaultTransition'),
              checked: defaultTransition() === it.id,
              action: () => setDefaultTransition(it.id),
            },
          ]}
        />
      )}
    </ItemBrowser>
  );
}

const LUTS = t('Imported LUTs');

export function FiltersTab(): JSX.Element {
  const [custom, { refetch }] = createResource(() => api().listCustomLuts());
  const items = createMemo(() => [
    ...FILTERS,
    ...(custom() ?? []).map((f): Item => ({ kind: 'filter', id: f.id, name: f.name, category: LUTS })),
  ]);
  const load = async (): Promise<void> => {
    try {
      const added = await api().importLut();
      if (!added) return;
      await refetch();
      toast(t('Imported {name}', { name: added.name }));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const remove = async (it: Item): Promise<void> => {
    if (
      !(await askConfirm(
        t('Delete LUT'),
        t('Delete “{name}”? Clips that use it will lose this filter.', { name: it.name }),
        {
          ok: t('Delete'),
          danger: true,
        },
      ))
    )
      return;
    try {
      await api().deleteCustomAsset(it.id);
      forgetItem(keyOf('filter', it.id));
      await refetch();
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <ItemBrowser
      items={items()}
      first={FILTERS[0]?.category}
      extra={[LUTS]}
      placeholder={t('Search filters')}
      gridClass="fx-grid"
      empty={(c) => (c === LUTS ? t('Import 3D look-up tables (.cube, 17 to 65 points).') : undefined)}
      head={(c) => (
        <Show when={c === LUTS}>
          <div class="atoolbar">
            <button class="btn" onClick={() => void load()}>
              <Icon name="CirclePlus" size={14} /> {t('Import .cube LUT')}
            </button>
          </div>
        </Show>
      )}
    >
      {(it) => (
        <FxCard
          item={it}
          badge={it.category === LUTS ? 'LUT' : undefined}
          onAdd={() => void A.applyFilter(it.id)}
          onDelete={it.category === LUTS ? () => void remove(it) : undefined}
        />
      )}
    </ItemBrowser>
  );
}

export function AdjustmentTab(): JSX.Element {
  return (
    <div class="tab-body">
      <div class="tab-content">
        <div class="grid-cards fx-grid">
          <ItemCard
            item={{ kind: 'adjustment', id: '', name: t('Adjustment layer'), category: '' }}
            class="fx-card"
            thumbClass="fx-thumb"
            onAdd={() => void A.addAdjustmentClip()}
          >
            <Icon name="SlidersHorizontal" size={22} />
          </ItemCard>
        </div>
        <PresetsPage
          kinds={['grade']}
          hint={t(
            'Right-click a clip on the timeline and choose “Save as preset”, then “Color and filter”, to keep its color here.',
          )}
        />
      </div>
    </div>
  );
}
