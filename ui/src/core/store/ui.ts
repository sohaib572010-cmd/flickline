// UI state: selection, panels, timeline viewport, tools and toggles.
import { createStore } from 'solid-js/store';

export type LeftTab =
  'import' | 'audio' | 'text' | 'stickers' | 'effects' | 'transitions' | 'captions' | 'filters' | 'adjustment';
export type LayoutPreset = 'default' | 'media' | 'player' | 'inspector' | 'vertical';
export type Tool = 'select' | 'split';
export type DialogId =
  | 'export'
  | 'shortcuts'
  | 'settings'
  | 'projectSettings'
  | 'about'
  | 'relink'
  | 'crop'
  | 'cover'
  | 'record'
  | 'update'
  | null;

export interface UiState {
  view: 'home' | 'editor';
  selection: string[];
  selectedTransition: string | null;
  selectedKeyframe: { clip: string; path: string; id: string } | null;
  leftTab: LeftTab;
  inspectorTab: string;
  inspectorSub: Record<string, string>;
  layout: LayoutPreset;
  sizes: { top: number; left: number; right: number };
  /** Timeline zoom: pixels per second. */
  pxPerSec: number;
  scrollX: number;
  scrollY: number;
  tool: Tool;
  snapping: boolean;
  previewAxis: boolean;
  dialog: DialogId;
  quality: 'full' | 'half' | 'quarter';
  inPoint: number | null;
  outPoint: number | null;
  loop: boolean;
  debugOverlay: boolean;
  safeZones: boolean;
  gridOverlay: boolean;
  focus: 'timeline' | 'player' | 'panel' | 'inspector';
  toast: { id: number; text: string; kind: 'info' | 'error' } | null;
  fullscreen: boolean;
  keyframePanel: boolean;
  sourcePreviewId: string | null;
  /** Media-bin selection (asset ids), independent of the timeline selection. */
  mediaSelection: string[];
  eyedropperActive: boolean;
  /** Player shows all multicam angles (angle viewer). */
  multicamView: boolean;
  exportSelectedOnly: boolean;
  clipboard: { kind: 'clips' | 'attributes'; json: string } | null;
}

export const LAYOUTS: Record<LayoutPreset, { top: number; left: number; right: number }> = {
  default: { top: 0.55, left: 0.36, right: 0.3 },
  media: { top: 0.58, left: 0.46, right: 0.24 },
  player: { top: 0.62, left: 0.26, right: 0.24 },
  inspector: { top: 0.58, left: 0.28, right: 0.38 },
  vertical: { top: 0.68, left: 0.3, right: 0.3 },
};

export const [ui, setUi] = createStore<UiState>({
  view: 'home',
  selection: [],
  selectedTransition: null,
  selectedKeyframe: null,
  leftTab: 'import',
  inspectorTab: '',
  inspectorSub: {},
  layout: 'default',
  sizes: { ...LAYOUTS.default },
  pxPerSec: 60,
  scrollX: 0,
  scrollY: 0,
  tool: 'select',
  snapping: true,
  previewAxis: true,
  dialog: null,
  quality: 'full',
  inPoint: null,
  outPoint: null,
  loop: false,
  debugOverlay: false,
  safeZones: false,
  gridOverlay: false,
  focus: 'timeline',
  toast: null,
  fullscreen: false,
  keyframePanel: false,
  sourcePreviewId: null,
  mediaSelection: [],
  eyedropperActive: false,
  multicamView: false,
  exportSelectedOnly: false,
  clipboard: null,
});

let toastId = 0;
export function toast(text: string, kind: 'info' | 'error' = 'info'): void {
  const id = ++toastId;
  setUi('toast', { id, text, kind });
  window.setTimeout(() => {
    if (ui.toast?.id === id) setUi('toast', null);
  }, 3200);
}

export function select(ids: string[]): void {
  setUi({ selection: ids, selectedTransition: null, selectedKeyframe: null });
}
