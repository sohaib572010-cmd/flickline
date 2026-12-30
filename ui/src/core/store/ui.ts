// UI state: selection, panels, timeline viewport, tools and toggles.
import { tMessage } from '../i18n';
import { createStore } from 'solid-js/store';

export type LeftTab =
  'import' | 'audio' | 'text' | 'stickers' | 'effects' | 'transitions' | 'captions' | 'filters' | 'adjustment';
export type LayoutPreset = 'default' | 'media' | 'player' | 'inspector' | 'vertical';
export type Tool = 'select' | 'split' | 'ripple' | 'roll' | 'slip' | 'slide' | 'hand';
export type Dock = 'mixer' | 'scopes' | 'history';
export type DialogId =
  | 'export'
  | 'exports'
  | 'still'
  | 'package'
  | 'timeline'
  | 'diagnostics'
  | 'notes'
  | 'shortcuts'
  | 'settings'
  | 'projectSettings'
  | 'about'
  | 'relink'
  | 'palette'
  | 'cover'
  | 'record'
  | 'update'
  | null;

/** One keyframe of a clip's property. */
export interface KeyRef {
  clip: string;
  path: string;
  id: string;
}

export interface UiState {
  view: 'home' | 'editor';
  selection: string[];
  selectedTransition: string | null;
  selectedKeys: KeyRef[];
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
  /** What a clip does where another one already is. */
  placeMode: 'auto' | 'insert' | 'overwrite';
  /** A click on a clip also moves the playhead there. */
  clickMovesPlayhead: boolean;
  /** Waveforms are drawn in decibels, so that quiet sound shows. */
  waveDb: boolean;
  /** Clips whose keyframe lanes are open. */
  expanded: string[];
  follow: 'page' | 'smooth' | 'off';
  snapping: boolean;
  previewAxis: boolean;
  dialog: DialogId;
  quality: 'full' | 'half' | 'quarter';
  inPoint: number | null;
  outPoint: number | null;
  loop: boolean;
  debugOverlay: boolean;
  /** Step of the tour; `null`: not shown. */
  tour: number | null;
  safeZones: boolean;
  gridOverlay: boolean;
  /** Where the before/after line of the player is (0 to 1); `null`: no comparison. */
  compare: number | null;
  focus: 'timeline' | 'player' | 'panel' | 'inspector';
  toast: { id: number; text: string; kind: 'info' | 'error' } | null;
  fullscreen: boolean;
  keyframePanel: boolean;
  /** Panel between the player row and the timeline. */
  dock: Dock | null;
  dockHeight: number;
  scopes: ('waveform' | 'parade' | 'vector' | 'histogram')[];
  sourcePreviewId: string | null;
  /** What of the source goes onto the timeline. */
  sourceTracks: 'both' | 'video' | 'audio';
  /** Folder shown in the media bin; `null`: the top. */
  mediaBin: string | null;
  /** Media-bin selection (asset ids), independent of the timeline selection. */
  mediaSelection: string[];
  eyedropperActive: boolean;
  /** Player shows all multicam angles (angle viewer). */
  multicamView: boolean;
  exportSelectedOnly: boolean;
  clipboard: { kind: 'clips' | 'attributes' | 'keys'; json: string } | null;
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
  selectedKeys: [],
  leftTab: 'import',
  inspectorTab: '',
  inspectorSub: {},
  layout: 'default',
  sizes: { ...LAYOUTS.default },
  pxPerSec: 60,
  scrollX: 0,
  scrollY: 0,
  tool: 'select',
  placeMode: 'auto',
  clickMovesPlayhead: true,
  waveDb: false,
  expanded: [],
  follow: 'page',
  snapping: true,
  previewAxis: true,
  dialog: null,
  quality: 'full',
  inPoint: null,
  outPoint: null,
  loop: false,
  debugOverlay: false,
  tour: null,
  safeZones: false,
  gridOverlay: false,
  compare: null,
  focus: 'timeline',
  toast: null,
  fullscreen: false,
  keyframePanel: false,
  dock: null,
  dockHeight: 280,
  scopes: ['parade', 'vector', 'histogram'],
  sourcePreviewId: null,
  sourceTracks: 'both',
  mediaBin: null,
  mediaSelection: [],
  eyedropperActive: false,
  multicamView: false,
  exportSelectedOnly: false,
  clipboard: null,
});

let toastId = 0;
export function toast(text: string, kind: 'info' | 'error' = 'info'): void {
  const id = ++toastId;
  if (kind === 'error') text = tMessage(text);
  setUi('toast', { id, text, kind });
  // Long messages stay long enough to be read.
  const ms = Math.min(12_000, Math.max(kind === 'error' ? 5000 : 3200, text.length * 70));
  window.setTimeout(() => {
    if (ui.toast?.id === id) setUi('toast', null);
  }, ms);
}

export function select(ids: string[]): void {
  setUi({ selection: ids, selectedTransition: null, selectedKeys: [] });
}
