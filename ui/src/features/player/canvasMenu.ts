// Right-click menu of the canvas.
import { startCrop } from '../../core/crop';
import type { MenuItem } from '../../components/Controls';
import { copy, cut, deleteSelected, duplicate, mirror, paste, rotate90 } from '../../core/actions';
import { alignTo, fitCanvas, flipVertical, reorder, resetTransform } from '../../core/arrange';
import { shortcutLabel } from '../../core/commands/registry';
import type { SceneLayer } from '../../core/scene';
import { select, setUi, ui } from '../../core/store/ui';
import { t } from '../../core/i18n';
import { isTextClip, openText } from '../../core/textSession';

const sep: MenuItem = { label: '', separator: true };
const go = (f: () => Promise<void> | void) => () => void f();

export function canvasMenu(target: SceneLayer | undefined, hits: SceneLayer[]): MenuItem[] {
  const canPaste = ui.clipboard?.kind === 'clips';
  const pasteItem: MenuItem = {
    label: t('Paste'),
    shortcut: shortcutLabel('edit.paste'),
    disabled: !canPaste,
    action: go(paste),
  };
  if (!target)
    return [
      pasteItem,
      sep,
      { label: t('Safe zones'), checked: ui.safeZones, action: () => setUi('safeZones', !ui.safeZones) },
      { label: t('Grid'), checked: ui.gridOverlay, action: () => setUi('gridOverlay', !ui.gridOverlay) },
    ];
  const { clip } = target;
  const kind = clip.kind.type;
  return [
    ...(isTextClip(clip)
      ? [
          {
            label: t('Edit text'),
            shortcut: shortcutLabel('text.edit'),
            action: () => openText(clip.id, { canvas: true, at: 'all' as const }),
          },
          sep,
        ]
      : []),
    ...(hits.length > 1
      ? [
          {
            label: t('Select layer'),
            submenu: hits.map((l) => ({
              label: l.clip.name || l.clip.kind.type,
              checked: ui.selection.includes(l.clip.id),
              action: () => select([l.clip.id]),
            })),
          },
        ]
      : []),
    { label: t('Cut'), shortcut: shortcutLabel('edit.cut'), action: go(cut) },
    { label: t('Copy'), shortcut: shortcutLabel('edit.copy'), action: copy },
    pasteItem,
    { label: t('Duplicate'), shortcut: shortcutLabel('edit.duplicate'), action: go(duplicate) },
    sep,
    {
      label: t('Order'),
      submenu: [
        { label: t('Bring to front'), action: go(() => reorder('front')) },
        { label: t('Bring forward'), shortcut: shortcutLabel('clip.forward'), action: go(() => reorder('forward')) },
        { label: t('Send backward'), shortcut: shortcutLabel('clip.backward'), action: go(() => reorder('backward')) },
        { label: t('Send to back'), action: go(() => reorder('back')) },
      ],
    },
    {
      label: t('Align'),
      submenu: [
        { label: t('Left'), action: go(() => alignTo(-1, null)) },
        { label: t('Center horizontally'), action: go(() => alignTo(0, null)) },
        { label: t('Right'), action: go(() => alignTo(1, null)) },
        sep,
        { label: t('Top'), action: go(() => alignTo(null, -1)) },
        { label: t('Center vertically'), action: go(() => alignTo(null, 0)) },
        { label: t('Bottom'), action: go(() => alignTo(null, 1)) },
      ],
    },
    { label: t('Fit canvas'), action: go(() => fitCanvas('fit')) },
    { label: t('Fill canvas'), action: go(() => fitCanvas('fill')) },
    { label: t('Mirror'), action: go(mirror) },
    { label: t('Flip vertically'), action: go(flipVertical) },
    { label: t('Rotate 90°'), action: go(rotate90) },
    ...(kind === 'media' || kind === 'sticker' ? [{ label: t('Crop…'), action: () => startCrop() }] : []),
    { label: t('Reset transform'), action: go(resetTransform) },
    sep,
    { label: t('Delete'), shortcut: shortcutLabel('clip.delete'), action: go(() => deleteSelected(false)) },
  ];
}
