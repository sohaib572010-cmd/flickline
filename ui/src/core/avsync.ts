// Linked picture and sound that no longer run together.
import { createMemo, createRoot, on } from 'solid-js';
import { fps, project, type ClipState } from './store/project';
import { frameDuration } from './time';

/** Where the source's first moment would be on the timeline, or null if that is not one place. */
function origin(c: ClipState): number | null {
  if (c.kind.type !== 'media' || c.kind.freeze !== null || c.kind.speed.type !== 'constant' || c.kind.reversed)
    return null;
  return c.start - c.kind.sourceIn / c.kind.speed.rate;
}

const offsets = createRoot(() =>
  createMemo(
    on([() => project.rev, () => project.id], () => {
      const links = new Map<string, ClipState[]>();
      for (const c of Object.values(project.clips)) if (c.link) links.set(c.link, [...(links.get(c.link) ?? []), c]);
      const out = new Map<string, number>();
      for (const list of links.values()) {
        for (const c of list) {
          const other = list.find((x) => x !== c && x.trackId !== c.trackId);
          if (!other || c.kind.type !== 'media' || other.kind.type !== 'media') continue;
          if (c.kind.media !== other.kind.media) continue;
          const [a, b] = [origin(c), origin(other)];
          if (a !== null && b !== null && Math.abs(a - b) >= frameDuration(fps()) / 2) out.set(c.id, Math.round(a - b));
        }
      }
      return out;
    }),
  ),
);

/** How much later than its linked partner a clip runs; 0 if they are in step. */
export const syncOffset = (id: string): number => offsets().get(id) ?? 0;
