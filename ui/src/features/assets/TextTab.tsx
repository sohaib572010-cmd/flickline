import { type JSX } from 'solid-js';
import * as A from '../../core/actions';
import { catalog, type TextPreset, type TextTemplate } from '../../core/catalog';
import { lookCss } from '../inspector/TextPanel';
import { ItemBrowser } from './Browser';
import { CaptionsTab } from './CaptionsTab';
import { ItemCard, type Item } from './common';
import { t } from '../../core/i18n';
import { PresetsPage } from './Presets';

type TextItem = Item & { style?: TextPreset['style']; template?: TextTemplate };

const BASIC = t('Basic');
const ITEMS: TextItem[] = [
  { kind: 'text', id: 'default', name: t('Default text'), category: BASIC },
  ...catalog.textPresets.map((p): TextItem => ({
    kind: 'text',
    id: p.id,
    name: p.name,
    category: t('Styles'),
    style: p.style,
  })),
  ...catalog.templates.map((x): TextItem => ({
    kind: 'template',
    id: x.id,
    name: x.name,
    category: t('Templates'),
    words: `${x.category} ${x.layers.map((l) => l.text).join(' ')}`,
    template: x,
  })),
];

function add(it: TextItem): void {
  if (it.kind === 'template') void A.addTextTemplate(it.id);
  else if (it.id === 'default') void A.addText();
  else void A.addTextPreset(it.id);
}

export function TextTab(): JSX.Element {
  return (
    <ItemBrowser
      items={ITEMS}
      first={BASIC}
      placeholder={t('Search text')}
      pages={[
        {
          id: 'mine',
          label: t('My styles'),
          page: () => (
            <PresetsPage
              kinds={['text', 'template']}
              hint={t(
                'Right-click a text on the timeline and choose “Save as preset”. Select several texts, stickers or shapes to save them as one template.',
              )}
            />
          ),
        },
        { id: 'captions', label: t('Captions'), page: () => <CaptionsTab importOnly /> },
      ]}
    >
      {(it) => (
        <ItemCard item={it} thumbClass={`text-thumb ${it.template ? 'tpl' : ''}`} onAdd={() => add(it)}>
          <span
            style={
              it.style
                ? { ...lookCss(it.style), 'font-size': '20px' }
                : { 'font-weight': 700, 'font-size': it.template ? '12px' : '15px', 'text-align': 'center' }
            }
          >
            {it.style ? t('Abc') : (it.template?.layers[0]?.text ?? it.name)}
          </span>
        </ItemCard>
      )}
    </ItemBrowser>
  );
}
