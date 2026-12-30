// Which shortcut contexts are active right now.
import { promptOpen } from '../../components/Prompt';
import { ui } from '../store/ui';
import type { Context } from './keymap';

/**
 * Ordered from least to most specific (later contexts win conflicts). Editing
 * shortcuts work wherever the focus is inside the editor: using the inspector
 * must not switch off Delete, Ctrl+B or the arrows. Text fields keep their own
 * keys (see `installKeyHandler`).
 */
export function activeContexts(): Context[] {
  const c: Context[] = ['global'];
  if (ui.view === 'editor') c.push('timeline');
  if (ui.focus === 'player') c.push('player');
  if (ui.focus === 'panel') c.push('media');
  if (ui.selectedKeys.length) c.push('keyframe');
  if (ui.dialog || promptOpen() || document.querySelector('[role=dialog][aria-modal=true]')) c.push('dialog');
  return c;
}
