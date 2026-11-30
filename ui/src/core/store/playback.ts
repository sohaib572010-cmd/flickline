// Playback state. The playhead is advanced at display rate from clock syncs
// without store churn: components read `playhead()` (a signal updated once
// per animation frame).
import { createSignal } from 'solid-js';
import type { ClockSync } from '../ipc/backend';
import { FLICKS_PER_SECOND } from '../time';

const [playhead, setPlayheadSignal] = createSignal(0);
const [playing, setPlaying] = createSignal(false);
const [rate, setRate] = createSignal(1);
export { playhead, playing, rate };

let sync: ClockSync = { time: 0, at: 0, rate: 1, playing: false };
let raf = 0;
/**
 * Set by a local pause until the backend confirms it. Periodic "playing"
 * syncs already in flight are ignored meanwhile, so the frozen playhead never
 * jumps forward and back after the click.
 */
let pauseSentAt = 0;
const PAUSE_CONFIRM_MS = 1000;

/** Extrapolated playhead from the last clock sync. */
export function clockNow(): number {
  if (!sync.playing) return Math.round(sync.time);
  return Math.round(sync.time + ((performance.now() - sync.at) / 1000) * sync.rate * FLICKS_PER_SECOND);
}

function tick(): void {
  setPlayheadSignal(Math.max(0, clockNow()));
  raf = sync.playing ? requestAnimationFrame(tick) : 0;
}

/** Drift beyond which a playing clock snaps instead of slewing (40 ms). */
const SNAP_FLICKS = 0.04 * FLICKS_PER_SECOND;

export function onClockSync(c: ClockSync): void {
  const time = Math.max(0, Math.round(c.time));
  if (pauseSentAt) {
    if (c.playing && performance.now() - pauseSentAt < PAUSE_CONFIRM_MS) return;
    pauseSentAt = 0;
  }
  // While playback continues at the same rate, the backend's periodic sync
  // arrives with variable IPC latency. Re-anchoring on every event made the
  // extrapolated clock jump back and forth by a few ms each time, so the
  // frame ring repeated or skipped frames (visible judder). Small drifts are
  // corrected gradually; real discontinuities (seek, loop, rate) still snap.
  if (c.playing && sync.playing && c.rate === sync.rate && c.rate !== 0) {
    const predicted = clockNow();
    const err = time - predicted;
    if (Math.abs(err) < SNAP_FLICKS) {
      sync = { ...c, time: Math.round(predicted + err * 0.25), at: performance.now() };
      return;
    }
  }
  // rate 0 while playing = the backend restarted playback here and holds the
  // clock until the audio is audible (no running ahead of the sound).
  sync = { ...c, time };
  setPlaying(c.playing);
  if (c.rate !== 0) setRate(c.rate);
  setPlayheadSignal(time);
  if (c.playing && !raf) raf = requestAnimationFrame(tick);
}

/**
 * Freezes the playhead where it is shown right now (local pause) and returns
 * that time, which the backend then pauses at.
 */
export function freezeForPause(): number {
  const t = Math.max(0, clockNow());
  pauseSentAt = performance.now();
  sync = { ...sync, time: t, at: performance.now(), playing: false };
  setPlaying(false);
  setPlayheadSignal(t);
  return t;
}

/** Local playhead move (seek/scrub) before the backend confirms. */
export function setPlayhead(t: number): void {
  const v = Math.max(0, Math.round(t));
  sync = { ...sync, time: v, at: performance.now() };
  setPlayheadSignal(v);
}
