import type { Backend } from './backend';

declare const __FLICKLINE_MOCK__: boolean;

let backend: Backend | null = null;

/** True inside the Tauri webview. */
export const inTauri = (): boolean => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export async function initBackend(): Promise<Backend> {
  if (backend) return backend;
  if (!__FLICKLINE_MOCK__ && inTauri()) {
    const { TauriBackend } = await import('./tauri');
    backend = new TauriBackend();
  } else {
    const { MockBackend } = await import('./mock');
    backend = await MockBackend.create();
  }
  return backend;
}

export function api(): Backend {
  if (!backend) throw new Error('backend not initialised');
  return backend;
}

/** Test hook. */
export function setBackend(b: Backend): void {
  backend = b;
}
