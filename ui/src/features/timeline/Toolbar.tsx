// The bar above the tracks: tools, frequent edits, switches and zoom.
import { type JSX } from 'solid-js';
import type { MenuItem } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import * as A from '../../core/actions';
import { runCommand, shortcutLabel } from '../../core/commands/registry';
import { pref, setPref } from '../../core/library';
import { project } from '../../core/store/project';
import { t } from '../../core/i18n';
import { setUi, ui, type Tool, type UiState } from '../../core/store/ui';

const TOOLS: { id: Tool; label: string; icon: IconName }[] = [
  { id: 'select', label: t('Select'), icon: 'MousePointer2' },
  { id: 'split', label: t('Split'), icon: 'Scissors' },
  { id: 'ripple', label: t('Ripple trim'), icon: 'ChevronsRight' },
  { id: 'roll', label: t('Roll cut'), icon: 'Columns2' },
  { id: 'slip', label: t('Slip'), icon: 'MoveHorizontal' },
  { id: 'slide', label: t('Slide'), icon: 'ArrowLeftRight' },
  { id: 'hand', label: t('Hand'), icon: 'Hand' },
];
const MODES: { id: UiState['placeMode']; label: string }[] = [
  { id: 'auto', label: t('Normal') },
  { id: 'insert', label: t('Insert') },
  { id: 'overwrite', label: t('Overwrite') },
];

const FOLLOW: { id: UiState['follow']; label: string }[] = [
  { id: 'page', label: t('Turn the page while playing') },
  { id: 'smooth', label: t('Keep the playhead in the middle') },
  { id: 'off', label: t('Do not follow the playhead') },
];

/** Choices of the timeline, kept for the next start. */
function viewItems(): MenuItem[] {
  return [
    ...FOLLOW.map((f) => ({
      label: f.label,
      checked: ui.follow === f.id,
      action: () => {
        setUi('follow', f.id);
        setPref('timeline.follow', f.id);
      },
    })),
    { separator: true },
    {
      label: t('A click on a clip moves the playhead'),
      checked: ui.clickMovesPlayhead,
      action: () => {
        setUi('clickMovesPlayhead', (v) => !v);
        setPref('timeline.clickMoves', ui.clickMovesPlayhead ? '1' : '0');
      },
    },
    {
      label: t('Waveforms in decibels'),
      checked: ui.waveDb,
      action: () => {
        setUi('waveDb', (v) => !v);
        setPref('timeline.waveDb', ui.waveDb ? '1' : '0');
      },
    },
  ];
}

/** Takes over the stored choices. */
export function loadTimelineView(): void {
  const follow = FOLLOW.find((f) => f.id === pref('timeline.follow', 'page'))?.id ?? 'page';
  setUi({
    follow,
    clickMovesPlayhead: pref('timeline.clickMoves', '1') === '1',
    waveDb: pref('timeline.waveDb', '0') === '1',
  });
}

export function Toolbar(props: { onMenu: (m: { x: number; y: number; items: MenuItem[] }) => void }): JSX.Element {
  const hint = (label: string, id: string): string => {
    const k = shortcutLabel(id);
    return k ? `${label} (${k})` : label;
  };
  const tool = (icon: IconName, label: string, id: string, disabled?: () => boolean): JSX.Element => (
    <button
      class="icon-btn"
      title={hint(label, id)}
      aria-label={label}
      disabled={disabled?.() ?? false}
      onClick={() => void runCommand(id)}
    >
      <Icon name={icon} size={16} />
    </button>
  );
  const toggle = (icon: IconName, label: string, id: string, on: () => boolean): JSX.Element => (
    <button
      class={`icon-btn ${on() ? 'active' : ''}`}
      title={hint(label, id)}
      aria-label={label}
      aria-pressed={on()}
      onClick={() => void runCommand(id)}
    >
      <Icon name={icon} size={16} />
    </button>
  );
  const below = (e: MouseEvent, items: MenuItem[]): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    props.onMenu({ x: r.left, y: r.bottom + 4, items });
  };
  const none = (): boolean => !ui.selection.length;
  const current = (): (typeof TOOLS)[number] | undefined => TOOLS.find((x) => x.id === ui.tool);
  return (
    <div class="tl-toolbar">
      <button
        class={`icon-btn pick ${ui.tool === 'select' ? '' : 'active'}`}
        title={hint(t('{name} tool', { name: current()?.label }), `tool.${ui.tool}`)}
        aria-label={t('Tool')}
        aria-haspopup="menu"
        onClick={(e) =>
          below(
            e,
            TOOLS.map((x) => ({
              label: x.label,
              shortcut: shortcutLabel(`tool.${x.id}`),
              checked: ui.tool === x.id,
              action: () => setUi('tool', x.id),
            })),
          )
        }
      >
        <Icon name={current()?.icon ?? 'MousePointer2'} size={16} />
        <Icon name="ChevronDown" size={10} />
      </button>
      <span class="sep" />
      {tool('Undo2', t('Undo'), 'edit.undo', () => !project.undoLabel)}
      {tool('Redo2', t('Redo'), 'edit.redo', () => !project.redoLabel)}
      <span class="sep" />
      {tool('SquareSplitHorizontal', t('Split'), 'clip.split')}
      {tool('ArrowLeftToLine', t('Delete left'), 'clip.deleteLeft')}
      {tool('ArrowRightToLine', t('Delete right'), 'clip.deleteRight')}
      {tool('Trash2', t('Delete'), 'clip.delete', () => none() && !ui.selectedTransition && !ui.selectedKeys.length)}
      {tool('Bookmark', t('Add marker'), 'marker.add')}
      {tool('Snowflake', t('Freeze frame'), 'clip.freeze')}
      {tool('Rewind', t('Reverse'), 'clip.reverse', none)}
      {tool('FlipHorizontal2', t('Mirror'), 'clip.mirror', none)}
      {tool('RotateCw', t('Rotate'), 'clip.rotate', none)}
      {tool('Crop', t('Crop'), 'clip.crop', none)}
      <div class="right">
        <button
          class="icon-btn"
          title={t('Record voiceover')}
          aria-label={t('Record voiceover')}
          onClick={() => window.dispatchEvent(new Event('flickline:record'))}
        >
          <Icon name="Mic" size={16} />
        </button>
        <span class="sep" />
        <button
          class={`mode ${ui.placeMode === 'auto' ? '' : 'active'}`}
          title={t('What a clip does where another one already is')}
          aria-label={t('Place mode')}
          aria-haspopup="menu"
          onClick={(e) =>
            below(
              e,
              MODES.map((m) => ({
                label: m.label,
                checked: ui.placeMode === m.id,
                action: () => setUi('placeMode', m.id),
              })),
            )
          }
        >
          {MODES.find((m) => m.id === ui.placeMode)?.label}
          <Icon name="ChevronDown" size={10} />
        </button>
        {toggle('Magnet', t('Main track magnet'), 'timeline.magnet', () => !!project.settings?.edit.magnet)}
        {toggle('AlignHorizontalSpaceAround', t('Auto snapping'), 'timeline.snap', () => ui.snapping)}
        {toggle('Link', t('Linkage'), 'timeline.linkage', () => !!project.settings?.edit.linkage)}
        {toggle('SeparatorVertical', t('Preview axis'), 'timeline.axis', () => ui.previewAxis)}
        <button
          class="icon-btn"
          title={t('Timeline options')}
          aria-label={t('Timeline options')}
          aria-haspopup="menu"
          onClick={(e) => below(e, viewItems())}
        >
          <Icon name="Settings2" size={16} />
        </button>
        <span class="sep" />
        {tool('Maximize', t('Fit timeline'), 'timeline.fit')}
        {tool('ZoomOut', t('Zoom out'), 'timeline.zoomOut')}
        <input
          class="zoom"
          type="range"
          min={0}
          max={1000}
          value={Math.round(A.zoomPosition() * 1000)}
          aria-label={t('Zoom')}
          onInput={(e) => A.setZoomPosition(Number(e.currentTarget.value) / 1000)}
        />
        {tool('ZoomIn', t('Zoom in'), 'timeline.zoomIn')}
      </div>
    </div>
  );
}
