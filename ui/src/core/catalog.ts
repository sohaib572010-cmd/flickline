// Built-in content catalog generated from Rust (cl-bindings -> catalog.json).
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

export const catalog = raw as unknown as Catalog;

export const categoriesOf = (items: readonly { category: string }[]): string[] => [
  ...new Set(items.map((i) => i.category)),
];
