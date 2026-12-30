// The picture the player shows right now, for panels that measure it.
import type { PreviewFrame } from './ipc/backend';

type Listener = (f: PreviewFrame) => void;
const listeners = new Set<Listener>();
let last: PreviewFrame | null = null;

export function frameShown(f: PreviewFrame): void {
  last = f;
  for (const l of listeners) l(f);
}
/** Calls `l` with the current picture and every following one. */
export function onShownFrame(l: Listener): () => void {
  listeners.add(l);
  if (last) l(last);
  return () => listeners.delete(l);
}
