// Built-in content catalog generated from Rust (cl-bindings -> catalog.json).
import { locale, t } from './i18n';
import raw from './ipc/catalog.json';
import type { AnimPresetInfo, BlendMode, SpeedPoint, TextStyle, VoicePreset } from './ipc/model';

export interface ParamDef {
  id: string;
  name: string;
  min: number;
  max: number;
  default: number;
  animatable: boolean;
}
export interface ColorDef {
  id: string;
  name: string;
  default: string;
}
export interface ShaderAsset {
  id: string;
  name: string;
  category: string;
  kind: string;
  params: ParamDef[];
  colors: ColorDef[];
  defaultDuration: number;
}
export interface FilterAsset {
  id: string;
  name: string;
  category: string;
}
export interface TextPreset {
  id: string;
  name: string;
  style: TextStyle;
}
export interface TemplateLayer {
  text: string;
  preset: string;
  fontSize: number;
  position: { x: number; y: number };
  animIn: string | null;
  animOut: string | null;
  start: number;
  duration: number;
}
export interface TextTemplate {
  id: string;
  name: string;
  category: string;
  layers: TemplateLayer[];
}
export interface StickerAsset {
  id: string;
  category: string;
  glyph: string;
  animation: string | null;
}
export interface SfxAsset {
  id: string;
  name: string;
  category: string;
  duration: number;
  file: string;
}
export interface Catalog {
  effects: ShaderAsset[];
  transitions: ShaderAsset[];
  filters: FilterAsset[];
  textPresets: TextPreset[];
  templates: TextTemplate[];
  bubbles: { id: string; name: string }[];
  stickers: StickerAsset[];
  animations: AnimPresetInfo[];
  sfx: SfxAsset[];
  curvePresets: { id: string; points: SpeedPoint[] }[];
  voicePresets: VoicePreset[];
  blendModes: BlendMode[];
}

/** The catalog in the interface language: names, categories and sample texts. */
function localized(c: Catalog): Catalog {
  if (locale === 'en') return c;
  const named = <T extends { name: string }>(list: T[]): T[] => list.map((x) => ({ ...x, name: t(x.name) }));
  const sorted = <T extends { category: string }>(list: T[]): T[] =>
    list.map((x) => ({ ...x, category: t(x.category) }));
  const shaders = (list: ShaderAsset[]): ShaderAsset[] =>
    sorted(named(list)).map((x) => ({ ...x, params: named(x.params), colors: named(x.colors) }));
  return {
    ...c,
    effects: shaders(c.effects),
    transitions: shaders(c.transitions),
    filters: sorted(named(c.filters)),
    textPresets: named(c.textPresets),
    templates: sorted(named(c.templates)).map((x) => ({
      ...x,
      layers: x.layers.map((l) => ({ ...l, text: t(l.text) })),
    })),
    bubbles: named(c.bubbles),
    stickers: sorted(c.stickers),
    animations: named(c.animations),
    sfx: sorted(named(c.sfx)),
  };
}

export const catalog = localized(raw as unknown as Catalog);

export const categoriesOf = (items: readonly { category: string }[]): string[] => [
  ...new Set(items.map((i) => i.category)),
];
