import { For, Match, Switch, createEffect, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { rtl, t } from '../../core/i18n';
import { setUi, ui, type LeftTab } from '../../core/store/ui';
import { AudioTab } from './AudioTab';
import { CaptionsTab } from './CaptionsTab';
import { AdjustmentTab, EffectsTab, FiltersTab, TransitionsTab } from './LookTabs';
import { MediaTab } from './MediaTab';
import { StickersTab } from './StickersTab';
import { TextTab } from './TextTab';
import './assets.css';

const TABS: { id: LeftTab; name: string; icon: IconName }[] = [
  { id: 'import', name: t('Import'), icon: 'MonitorPlay' },
  { id: 'audio', name: t('Audio'), icon: 'Music2' },
  { id: 'text', name: t('Text'), icon: 'Type' },
  { id: 'stickers', name: t('Stickers'), icon: 'Sticker' },
  { id: 'effects', name: t('Effects'), icon: 'Sparkles' },
  { id: 'transitions', name: t('Transitions'), icon: 'ArrowLeftRight' },
  { id: 'captions', name: t('Captions'), icon: 'Captions' },
  { id: 'filters', name: t('Filters'), icon: 'Aperture' },
  { id: 'adjustment', name: t('Adjustment'), icon: 'SlidersHorizontal' },
];

export function AssetPanel(): JSX.Element {
  let strip!: HTMLDivElement;
  createEffect(() => {
    strip.querySelector(`[data-tab=${ui.leftTab}]`)?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  });
  return (
    <div class="asset-panel">
      <div class="atabs-wrap">
        <div class="atabs" ref={strip} role="tablist">
          <For each={TABS}>
            {(tab) => (
              <button
                role="tab"
                aria-selected={ui.leftTab === tab.id}
                data-tab={tab.id}
                class={`atab ${ui.leftTab === tab.id ? 'active' : ''}`}
                onClick={() => setUi('leftTab', tab.id)}
              >
                <Icon name={tab.icon} size={17} />
                <span>{tab.name}</span>
              </button>
            )}
          </For>
        </div>
        <button
          class="icon-btn more"
          aria-label={t('Scroll tabs')}
          onClick={() =>
            strip.scrollBy({
              left: (Math.abs(strip.scrollLeft) > 10 ? -400 : 400) * (rtl ? -1 : 1),
              behavior: 'smooth',
            })
          }
        >
          <Icon name="ChevronsRight" size={16} class="flip" />
        </button>
      </div>
      <Switch>
        <Match when={ui.leftTab === 'import'}>
          <MediaTab />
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
          <EffectsTab />
        </Match>
        <Match when={ui.leftTab === 'transitions'}>
          <TransitionsTab />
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
