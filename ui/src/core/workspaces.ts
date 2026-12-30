// Named arrangements of the panels.
import { askText } from '../components/Prompt';
import { library, setWorkspaces, type Workspace } from './library';
import { LAYOUTS, setUi, toast, ui, type LayoutPreset, type UiState } from './store/ui';
import { t } from './i18n';
import { clamp, uuidv7 } from './util';

type Arrangement = Pick<UiState, 'layout' | 'sizes' | 'dock' | 'dockHeight' | 'keyframePanel'>;

const current = (): Arrangement => ({
  layout: ui.layout,
  sizes: { ...ui.sizes },
  dock: ui.dock,
  dockHeight: ui.dockHeight,
  keyframePanel: ui.keyframePanel,
});

export async function saveWorkspace(): Promise<void> {
  const name = (await askText(t('Save workspace'), '', { label: t('Name'), ok: t('Save') }))?.trim();
  if (!name) return;
  const old = library.workspaces.find((w) => w.name === name);
  const entry: Workspace = { id: old?.id ?? uuidv7(), name, data: current() };
  setWorkspaces([...library.workspaces.filter((w) => w.id !== entry.id), entry]);
  toast(old ? t('Updated “{name}”', { name }) : t('Saved “{name}”', { name }));
}

/** Restores an arrangement; what it lacks or got out of range stays usable. */
export function applyWorkspace(w: Workspace): void {
  const d = w.data as Partial<Arrangement>;
  const s = { ...LAYOUTS.default, ...(d.sizes ?? {}) };
  setUi({
    layout: d.layout && d.layout in LAYOUTS ? d.layout : 'default',
    sizes: { top: clamp(s.top, 0.25, 0.8), left: clamp(s.left, 0.18, 0.6), right: clamp(s.right, 0.18, 0.5) },
    dock: d.dock ?? null,
    dockHeight: clamp(d.dockHeight ?? 280, 160, 900),
    keyframePanel: !!d.keyframePanel,
  });
}

export const removeWorkspace = (id: string): void => setWorkspaces(library.workspaces.filter((w) => w.id !== id));

export const applyLayout = (l: LayoutPreset): void => setUi({ layout: l, sizes: { ...LAYOUTS[l] } });
