// Resting the pointer on an effect, filter, transition or preset shows it on
// the picture. Nothing is changed: it is a live edit that is always cancelled.
import { cutFor } from './actions';
import type { DragPayload } from './dnd';
import { insertionOf, lookCommands, placeCommands, transitionCommand } from './insert';
import type { Command } from './ipc/model';
import { beginLive, liveIsOpen, type LiveEdit } from './live';
import { project } from './store/project';
import { playhead, playing } from './store/playback';
import { ui } from './store/ui';
import { t } from './i18n';
import { textSession } from './textSession';

const REST_MS = 160;
const STEP_MS = 40;

let timer: ReturnType<typeof setTimeout> | undefined;
let ticker: ReturnType<typeof setInterval> | undefined;
let edit: LiveEdit | null = null;

export function endHover(): void {
  clearTimeout(timer);
  clearInterval(ticker);
  timer = ticker = undefined;
  edit?.cancel();
  edit = null;
}

export function startHover(p: DragPayload): void {
  endHover();
  if (liveIsOpen() || playing() || textSession() || !project.open) return;
  timer = setTimeout(() => show(p), REST_MS);
}

/** Shows commands at a time; `span` plays that stretch again and again. */
export function hoverCommands(commands: Command[], at: number, span?: [number, number]): void {
  endHover();
  if (!commands.length || liveIsOpen() || playing()) return;
  const e = beginLive(t('Preview'), { kind: 'preview', onEnd: () => clearInterval(ticker) });
  edit = e;
  if (!span) {
    e.update(commands, { previewTime: Math.round(at) });
    return;
  }
  const t0 = performance.now();
  const [from, to] = span;
  // Runs at the speed of playback, with a short rest at the end.
  const len = Math.max(1, to - from);
  const ms = len / 705_600;
  const tick = (): void => {
    const k = Math.min(1, ((performance.now() - t0) % (ms + 400)) / ms);
    e.update(commands, { previewTime: Math.round(from + k * (len - 1)) });
  };
  tick();
  ticker = setInterval(tick, STEP_MS);
}

function show(p: DragPayload): void {
  if (p.kind === 'transition') {
    const cut = cutFor();
    if (!cut) return;
    const cmd = transitionCommand(p.id, cut);
    const d = cmd.type === 'setTransition' ? (cmd.transition?.duration ?? 0) : 0;
    hoverCommands([cmd], cut.time, [cut.time - d / 2, cut.time + d / 2]);
    return;
  }
  const clips = ui.selection.flatMap((id) => project.clips[id] ?? []);
  const onto = lookCommands(p, clips);
  const t = playhead();
  if (onto.length) {
    const shown = clips.find((c) => c.start <= t && t < c.start + c.duration) ?? clips[0];
    const inside = shown && t >= shown.start && t < shown.start + shown.duration;
    hoverCommands(onto, inside || !shown ? t : shown.start + shown.duration / 2);
    return;
  }
  const ins = insertionOf(p);
  if (ins?.clips.length) hoverCommands(placeCommands(ins, t, { type: 'auto' }), t);
}
