// Dotted paths into clip documents (`kind.visual.position`).

/** Reads a dotted path from an object. */
export function getPath(obj: unknown, path: string): unknown {
  let cur: unknown = obj;
  for (const seg of path.split('.')) {
    if (cur === null || typeof cur !== 'object') return undefined;
    cur = (cur as Record<string, unknown>)[seg];
  }
  return cur;
}

/** Builds a merge patch `{a: {b: value}}` from a dotted path. */
export function patchAt(path: string, value: unknown): unknown {
  return path
    .split('.')
    .reverse()
    .reduce<unknown>((acc, seg) => ({ [seg]: acc }), value);
}

/** One merge patch from several dotted paths. */
export function patchAll(values: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [path, value] of Object.entries(values)) {
    const keys = path.split('.');
    const last = keys.pop() ?? '';
    let at = out;
    for (const k of keys) at = (at[k] ??= {}) as Record<string, unknown>;
    at[last] = value;
  }
  return out;
}

const plain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/**
 * A merge patch that turns `now` into exactly `next`: what `next` leaves out is
 * removed instead of staying as it is.
 */
export function replacing(now: unknown, next: unknown): unknown {
  if (!plain(now) || !plain(next)) return next;
  const out: Record<string, unknown> = {};
  for (const k of Object.keys(now)) if (now[k] !== undefined && next[k] === undefined) out[k] = null;
  for (const [k, v] of Object.entries(next)) if (v !== undefined) out[k] = replacing(now[k], v);
  return out;
}
