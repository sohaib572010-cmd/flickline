// The caption reader and writer live in Rust; tests use the WASM build.
import { readFileSync } from 'node:fs';
import type { Captions, Cue } from '../src/core/ipc/model';
import { formatCaptions, initSync, parseCaptions as parse } from '../src/core/wasm/cl_wasm.js';

initSync({ module: readFileSync('src/core/wasm/cl_wasm_bg.wasm') });

type Plain = Pick<Cue, 'start' | 'end' | 'text'>;

export function parseCaptionsWithWarnings(
  text: string,
  ext: string,
): { cues: Plain[]; warnings: Captions['warnings'] } {
  const { cues, warnings } = JSON.parse(parse(text, ext)) as Captions;
  return { cues: cues.map(({ start, end, text: t }) => ({ start, end, text: t })), warnings };
}
export const parseCaptions = (text: string, ext: string): Plain[] => parseCaptionsWithWarnings(text, ext).cues;
export const formatSrt = (cues: Plain[]): string => formatCaptions(JSON.stringify(cues), 'srt');
