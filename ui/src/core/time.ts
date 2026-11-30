// Flick time helpers mirroring cl-core (ADR-0006). Time values are integer
// flicks carried as JS numbers (exact below 2^53).
import type { Rational } from './ipc/model';

export const FLICKS_PER_SECOND = 705_600_000;

export const fpsValue = (r: Rational): number => r.num / r.den;
export const secondsToFlicks = (s: number): number => Math.round(s * FLICKS_PER_SECOND);
export const flicksToSeconds = (t: number): number => t / FLICKS_PER_SECOND;
export const frameDuration = (r: Rational): number => Math.round((FLICKS_PER_SECOND * r.den) / r.num);
export const frameIndex = (t: number, r: Rational): number =>
  Math.floor((t * r.num) / (FLICKS_PER_SECOND * r.den) + 1e-9);
export const fromFrames = (n: number, r: Rational): number => Math.floor((n * FLICKS_PER_SECOND * r.den) / r.num);
export const snapToFrame = (t: number, r: Rational): number =>
  fromFrames(Math.round((t * r.num) / (FLICKS_PER_SECOND * r.den)), r);
export const floorToFrame = (t: number, r: Rational): number => fromFrames(frameIndex(t, r), r);

const isDrop = (r: Rational): boolean => r.den === 1001 && (r.num === 30000 || r.num === 60000);
const nominal = (r: Rational): number => Math.ceil(r.num / r.den);
const pad = (n: number): string => String(n).padStart(2, '0');

function toDropDisplay(frame: number, nom: number): number {
  const d = Math.floor(nom / 15);
  const per10 = nom * 600 - d * 9;
  const perMin = nom * 60 - d;
  const tens = Math.floor(frame / per10);
  const rem = frame % per10;
  const extra = rem > d ? d * Math.floor((rem - d) / perMin) : 0;
  return frame + d * 9 * tens + extra;
}

function fromDropDisplay(display: number, nom: number): number {
  const d = Math.floor(nom / 15);
  const mins = Math.floor(display / (nom * 60));
  return display - d * (mins - Math.floor(mins / 10));
}

/** `HH:MM:SS:FF` (`;` before frames for drop-frame rates). */
export function formatTimecode(t: number, r: Rational): string {
  const neg = t < 0;
  const frame = frameIndex(Math.abs(t), r);
  const nom = nominal(r);
  const drop = isDrop(r);
  const disp = drop ? toDropDisplay(frame, nom) : frame;
  const ff = disp % nom;
  const total = Math.floor(disp / nom);
  return `${neg ? '-' : ''}${pad(Math.floor(total / 3600))}:${pad(Math.floor(total / 60) % 60)}:${pad(total % 60)}${drop ? ';' : ':'}${pad(ff)}`;
}

/** Parses `HH:MM:SS:FF`, `MM:SS:FF`, `SS:FF` or seconds. Returns null on error. */
export function parseTimecode(s: string, r: Rational): number | null {
  const str = s.trim();
  if (!/[:;]/.test(str)) {
    const v = Number(str);
    return Number.isFinite(v) && str !== '' ? secondsToFlicks(v) : null;
  }
  const parts = str.split(/[:;]/).map((p) => Number(p));
  if (parts.some((p) => !Number.isInteger(p) || p < 0)) return null;
  const [hh, mm, ss, ff] =
    parts.length === 4 ? parts : parts.length === 3 ? [0, ...parts] : parts.length === 2 ? [0, 0, ...parts] : [];
  if (hh === undefined || mm === undefined || ss === undefined || ff === undefined) return null;
  const nom = nominal(r);
  if (mm >= 60 || ss >= 60 || ff >= nom) return null;
  const disp = (hh * 3600 + mm * 60 + ss) * nom + ff;
  return fromFrames(isDrop(r) ? fromDropDisplay(disp, nom) : disp, r);
}

/** Ruler label `MM:SS` (or `HH:MM:SS`). */
export function formatRuler(t: number): string {
  const s = Math.max(0, Math.floor(t / FLICKS_PER_SECOND));
  return s >= 3600
    ? `${pad(Math.floor(s / 3600))}:${pad(Math.floor(s / 60) % 60)}:${pad(s % 60)}`
    : `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
}

/** Compact duration for badges, e.g. `00:26` or `1:02:03`. */
export function formatShort(t: number): string {
  return formatRuler(t);
}
