export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));
export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

/** Lower bound: first index with key(item) >= value (sorted arrays). */
export function lowerBound<T>(arr: readonly T[], value: number, key: (x: T) => number): number {
  let lo = 0;
  let hi = arr.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    const item = arr[mid];
    if (item !== undefined && key(item) < value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

export function uuidv7(): string {
  const ms = BigInt(Date.now());
  const rnd = crypto.getRandomValues(new Uint8Array(10));
  const hex = (n: bigint, len: number): string => n.toString(16).padStart(len, '0');
  const r = Array.from(rnd, (b) => b.toString(16).padStart(2, '0')).join('');
  const variant = ((rnd[2] ?? 0) & 0x3f) | 0x80;
  return `${hex(ms >> 16n, 8)}-${hex(ms & 0xffffn, 4)}-7${r.slice(0, 3)}-${variant.toString(16)}${r.slice(6, 8)}-${r.slice(8, 20)}`;
}

export const isMac = false;

/** Upper-cases the first character (`'chipmunk'` → `'Chipmunk'`). */
export const capitalize = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** True for an absolute file path (`/x`, `C:\\x`, `\\\\server\\x`), false for URLs and relative paths. */
export function isAbsolutePath(path: string): boolean {
  return /^(\/|[A-Za-z]:[\\/]|\\\\)/.test(path);
}

/** Last path segment of a native path (handles `/` and Windows `\\`). */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}
