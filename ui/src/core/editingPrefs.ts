// Editing preferences of the user, kept at hand so that creating a clip or
// starting a drag never waits for the backend.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import type { AppSettings, EditingSettings } from './ipc/model';

const [editing, setEditing] = createSignal<EditingSettings>({
  imageDurationMs: 5000,
  transitionDurationMs: 500,
  snapThresholdPx: 8,
});
export { editing };

/** Takes over settings that were just loaded or saved. */
export function noteSettings(s: AppSettings): void {
  setEditing({ ...s.editing });
}

export async function loadEditingPrefs(): Promise<void> {
  try {
    noteSettings(await api().getSettings());
  } catch {
    /* keep the defaults */
  }
}
