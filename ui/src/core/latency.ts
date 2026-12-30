// Frame latency meter: tells interested parties when a preview frame reached
// the screen, and measures input → picture for running gestures. Used by the
// performance overlay and by the bench harness.
export interface DrawInfo {
  /** Packet sequence number. */
  seq: number;
  /** Newest gesture step the frame shows (0 = committed state). */
  live: number;
  width: number;
  renderMs: number;
  uploadMs: number;
  at: number;
}

type Listener = (d: DrawInfo) => void;
const listeners = new Set<Listener>();

const KEEP = 120;
const samples: number[] = [];
let sent: { seq: number; at: number }[] = [];

/** A gesture step was handed to the backend; `at` = when its input arrived. */
export function noteStep(seq: number, at: number): void {
  sent.push({ seq, at });
  // Steps that never got a picture of their own (hidden window, replaced).
  if (sent.length > KEEP) sent = sent.slice(-KEEP);
}

/** Called by the player right after a frame was drawn. */
export function noteDraw(d: DrawInfo): void {
  if (d.live > 0 && sent.length) {
    // One picture answers every step up to its own; the newest one counts.
    let hit: { seq: number; at: number } | undefined;
    for (const s of sent) if (s.seq <= d.live) hit = s;
    if (hit) {
      sent = sent.filter((s) => s.seq > d.live);
      samples.push(d.at - hit.at);
      if (samples.length > KEEP) samples.shift();
    }
  }
  for (const l of listeners) l(d);
}

export function onDraw(l: Listener): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Input → picture times of the latest gesture steps, in ms. */
export function editLatency(): { n: number; p50: number; p95: number; max: number } | null {
  if (!samples.length) return null;
  const s = [...samples].sort((a, b) => a - b);
  const q = (p: number): number => s[Math.min(s.length - 1, Math.floor(p * s.length))] ?? 0;
  return { n: s.length, p50: q(0.5), p95: q(0.95), max: q(1) };
}
