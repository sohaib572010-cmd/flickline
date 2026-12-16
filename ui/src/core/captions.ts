// Caption parsing/formatting (SRT, WebVTT, LRC) for the captions panel.
// Mirrors cl-project-io::captions.
import { secondsToFlicks, FLICKS_PER_SECOND } from './time';

export interface Cue {
  start: number;
  end: number;
  text: string;
}

function ts(s: string): number | null {
  const m = /^(?:(\d+):)?(\d{1,2}):(\d{1,2}(?:[.,]\d+)?)$/.exec(s.trim());
  if (!m) return null;
  const h = Number(m[1] ?? 0);
  const mi = Number(m[2]);
  const se = Number((m[3] ?? '0').replace(',', '.'));
  if (mi >= 60 || se >= 60) return null;
  return secondsToFlicks(h * 3600 + mi * 60 + se);
}

const strip = (s: string): string => s.replace(/<[^>]*>/g, '');

/** A non-fatal problem found while importing (1-based line numbers). */
export interface CaptionWarning {
  lines: number[];
  msg: string;
}

/** Parses a cue timing line (`start --> end [settings]`), if it is one. */
function timing(l: string): [number, number] | null {
  if (!l.includes('-->')) return null;
  const [a, b] = l.split('-->');
  const start = ts(a ?? '');
  const end = ts((b ?? '').trim().split(/\s+/)[0] ?? '');
  return start !== null && end !== null ? [start, end] : null;
}

export function parseCaptions(text: string, format: 'srt' | 'vtt' | 'lrc'): Cue[] {
  return parseCaptionsWithWarnings(text, format).cues;
}

/**
 * Like {@link parseCaptions}, but also reports recoverable problems in malformed
 * input, e.g. an SRT cue missing the blank line before the next cue.
 */
export function parseCaptionsWithWarnings(
  text: string,
  format: 'srt' | 'vtt' | 'lrc',
): { cues: Cue[]; warnings: CaptionWarning[] } {
  const warnings: CaptionWarning[] = [];
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  if (format === 'lrc') {
    const stamps: { t: number; text: string }[] = [];
    for (const raw of lines) {
      const tags = [...raw.matchAll(/\[(\d+:\d+(?:\.\d+)?)\]/g)];
      const body = raw.replace(/\[[^\]]*\]/g, '').trim();
      for (const tg of tags) {
        const t = ts(tg[1] ?? '');
        if (t !== null) stamps.push({ t, text: body });
      }
    }
    stamps.sort((a, b) => a.t - b.t);
    const cues = stamps
      .map((s, i) => ({ start: s.t, end: stamps[i + 1]?.t ?? s.t + 3 * FLICKS_PER_SECOND, text: s.text }))
      .filter((c) => c.text && c.end > c.start);
    return { cues, warnings };
  }
  const cues: Cue[] = [];
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i] ?? '';
    if (!l.includes('-->')) continue;
    const [a, b] = l.split('-->');
    const start = ts(a ?? '');
    const end = ts((b ?? '').trim().split(/\s+/)[0] ?? '');
    const body: string[] = [];
    while (i + 1 < lines.length && (lines[i + 1] ?? '').trim() !== '') {
      const next = lines[i + 1] ?? '';
      // A timing line inside a cue body means the blank separator before the next
      // cue is missing: end this cue here and drop the stray index line.
      if (timing(next)) {
        const at = [i + 2];
        if (/^\d+$/.test((body[body.length - 1] ?? '').trim())) {
          body.pop();
          at.unshift(i + 1);
        }
        const what = at.length === 2 ? 'index/timing lines' : 'timing line';
        warnings.push({
          lines: at,
          msg: `missing blank line before cue at line ${at.join('/')} (${what}); split into a new cue`,
        });
        break;
      }
      body.push(strip(lines[++i] ?? ''));
    }
    if (start !== null && end !== null && end > start) cues.push({ start, end, text: body.join('\n') });
  }
  return { cues: cues.sort((x, y) => x.start - y.start), warnings };
}

const pad = (n: number, w = 2): string => String(n).padStart(w, '0');
function fmt(t: number, sep: string): string {
  const ms = Math.round((t / FLICKS_PER_SECOND) * 1000);
  return `${pad(Math.floor(ms / 3600000))}:${pad(Math.floor(ms / 60000) % 60)}:${pad(Math.floor(ms / 1000) % 60)}${sep}${pad(ms % 1000, 3)}`;
}

export function formatSrt(cues: Cue[]): string {
  return cues.map((c, i) => `${i + 1}\n${fmt(c.start, ',')} --> ${fmt(c.end, ',')}\n${c.text}\n`).join('\n');
}
