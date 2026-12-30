// Instant low-latency preview player for built-in sound effects.
// Uses Web Audio API with an in-memory AudioBuffer cache so re-auditioning any
// clip is instantaneous, and toggling stops playback cleanly.
import { createSignal } from 'solid-js';
import { api } from './ipc';
import { t } from './i18n';
import { toast } from './store/ui';

const [playingSfxId, setPlayingSfxId] = createSignal<string | null>(null);
const [loadingSfxId, setLoadingSfxId] = createSignal<string | null>(null);

let audioCtx: AudioContext | null = null;
let currentSource: AudioBufferSourceNode | null = null;
let playGen = 0;
const bufferCache = new Map<string, AudioBuffer>();

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  audioCtx ??= new Ctor();
  return audioCtx;
}

export { playingSfxId, loadingSfxId };

export function stopSfxPreview(): void {
  playGen++;
  if (currentSource) {
    try {
      currentSource.onended = null;
      currentSource.stop();
      currentSource.disconnect();
    } catch {
      /* already stopped */
    }
    currentSource = null;
  }
  setPlayingSfxId(null);
  setLoadingSfxId(null);
}

/** Toggles live audio preview for a bundled sound effect (`sfx/<id>.wav`). */
export async function toggleSfxPreview(id: string, file: string): Promise<void> {
  if (playingSfxId() === id || loadingSfxId() === id) {
    stopSfxPreview();
    return;
  }
  stopSfxPreview();
  const gen = playGen;
  const ctx = getAudioContext();
  if (!ctx) {
    toast(t('Audio preview unavailable in this environment'), 'error');
    return;
  }
  if (ctx.state === 'suspended') {
    try {
      await ctx.resume();
    } catch {
      /* ignore */
    }
  }
  const url = api().sfxUrl(file);
  if (!url) {
    // Browser mock mode: play a subtle confirmation tone so the preview toggle is testable.
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(520, ctx.currentTime);
    osc.frequency.exponentialRampToValueAtTime(880, ctx.currentTime + 0.14);
    gain.gain.setValueAtTime(0.12, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 0.18);
    osc.connect(gain);
    gain.connect(ctx.destination);
    setPlayingSfxId(id);
    osc.onended = () => {
      if (playGen === gen) setPlayingSfxId(null);
    };
    osc.start();
    osc.stop(ctx.currentTime + 0.18);
    return;
  }

  try {
    let buffer = bufferCache.get(file);
    if (!buffer) {
      setLoadingSfxId(id);
      const res = await fetch(url);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const raw = await res.arrayBuffer();
      buffer = await ctx.decodeAudioData(raw.slice(0));
      if (bufferCache.size > 64) {
        const first = bufferCache.keys().next().value;
        if (first) bufferCache.delete(first);
      }
      bufferCache.set(file, buffer);
    }
    if (playGen !== gen) return;
    setLoadingSfxId(null);
    const src = ctx.createBufferSource();
    src.buffer = buffer;
    src.connect(ctx.destination);
    currentSource = src;
    setPlayingSfxId(id);
    src.onended = () => {
      if (playGen === gen) {
        currentSource = null;
        setPlayingSfxId(null);
      }
    };
    src.start(0);
  } catch (err) {
    if (playGen === gen) {
      setLoadingSfxId(null);
      setPlayingSfxId(null);
      toast(t('Could not preview sound: {err}', { err: String(err) }), 'error');
    }
  }
}
