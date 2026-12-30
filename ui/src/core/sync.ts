// Keeps the UI's copy of the project in step with the backend.
//
// All model mutations go through one FIFO, so the backend sees them in the
// order the user produced them and undo never overtakes an edit. Replies carry
// revisions; one that arrives ahead of an earlier one waits for it.
import { tMessage } from './i18n';
import { batch } from 'solid-js';
import { api } from './ipc';
import type { ApplyResult } from './ipc/model';
import { getPath } from './path';
import { applyResult, loadSnapshot, project } from './store/project';
import { select, setUi, toast, ui } from './store/ui';

let chain: Promise<unknown> = Promise.resolve();

export function serial<T>(f: () => Promise<T>): Promise<T> {
  const p = chain.then(f, f);
  chain = p.catch(() => undefined);
  return p;
}

/** Waits until every queued command has been applied (tests, export). */
export function settled(): Promise<void> {
  return serial(() => Promise.resolve());
}

/** How long a reply may wait for the one before it. */
const GAP_MS = 150;
const early = new Map<number, { r: ApplyResult; done: () => void }>();

function drain(): void {
  for (const rev of [...early.keys()].sort((a, b) => a - b)) {
    if (rev > project.rev + 1) return;
    const e = early.get(rev);
    early.delete(rev);
    if (!e) continue;
    if (rev === project.rev + 1) applyResult(e.r);
    e.done();
  }
}

/** Reloads the whole project from the backend. */
export async function resync(): Promise<void> {
  loadSnapshot(await api().snapshot());
  drain();
}

/**
 * Applies a reply to the store. `also` runs in the same update, so nothing is
 * drawn between the two. Resolves when the store holds the result.
 */
export async function receive(r: ApplyResult, also?: () => void): Promise<void> {
  // What the edit did besides what was asked for.
  if (r.notices.length) toast(r.notices.map(tMessage).join(' · '));
  if (r.reload) {
    // Undo went to another timeline: show that one.
    await resync();
    also?.();
    pruneSelection();
    return;
  }
  let ok = false;
  batch(() => {
    ok = applyResult(r);
    if (ok) also?.();
  });
  if (ok) {
    drain();
    pruneSelection();
    return;
  }
  // A background change (proxy ready, import) has an earlier revision that is
  // still on its way: wait for it briefly before reloading everything.
  const { id } = project;
  const inTime = await new Promise<boolean>((resolve) => {
    const t = setTimeout(() => {
      early.delete(r.rev);
      resolve(false);
    }, GAP_MS);
    early.set(r.rev, {
      r,
      done: () => {
        clearTimeout(t);
        resolve(true);
      },
    });
  });
  if (!inTime && project.id === id && project.open) await resync();
  also?.();
  pruneSelection();
}

/** Applies a backend-pushed patch (imports, proxies, relink, recordings). */
export function applyExternalPatch(r: ApplyResult): void {
  void receive(r).catch(() => undefined); // the project may have closed
}

/**
 * Drops references to entities that no longer exist (deleted clips/media,
 * removed transitions/keyframes), so no panel, gizmo or overlay keeps
 * showing a stale "ghost" of something that was deleted.
 */
export function pruneSelection(): void {
  const valid = ui.selection.filter((id) => project.clips[id]);
  if (valid.length !== ui.selection.length) select(valid);
  const tr = ui.selectedTransition;
  if (tr && !project.clips[tr]?.transitionOut) setUi('selectedTransition', null);
  const keys = ui.selectedKeys.filter((k) => {
    const c = project.clips[k.clip];
    return (
      !!c &&
      !!(getPath(c, k.path) as { keyframes?: { id: string }[] } | undefined)?.keyframes?.some((x) => x.id === k.id)
    );
  });
  if (keys.length !== ui.selectedKeys.length) setUi('selectedKeys', keys);
  const media = ui.mediaSelection.filter((id) => project.media[id]);
  if (media.length !== ui.mediaSelection.length) setUi('mediaSelection', media);
  if (ui.sourcePreviewId && !project.media[ui.sourcePreviewId]) setUi('sourcePreviewId', null);
}
