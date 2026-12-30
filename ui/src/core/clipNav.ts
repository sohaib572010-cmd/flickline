// Going from clip to clip with the keyboard, and what a screen reader says about it.
import { createSignal } from 'solid-js';
import { reveal } from './actions';
import { playhead } from './store/playback';
import { clipsOf, project, trackList, type ClipState } from './store/project';
import { ui } from './store/ui';
import { t as tr } from './i18n';
import { formatShort } from './time';

const [said, say] = createSignal('');
/** Text of the live region of the timeline. */
export const spoken = said;

export const trackTitle = (id: string): string => {
  const t = project.tracks[id];
  return t?.name || (t?.isMain ? tr('Main') : (t?.kind ?? ''));
};

function go(c: ClipState | undefined): void {
  if (!c) return;
  reveal([c.id]);
  const kind = { ...c }.kind.type;
  say(`${c.name || kind}, ${trackTitle(c.trackId)}, ${formatShort(c.start)}, ${formatShort(c.duration)}`);
}

const nearest = (list: ClipState[], t: number): ClipState | undefined =>
  list.reduce<ClipState | undefined>(
    (a, b) => (!a || Math.abs(b.start - t) < Math.abs(a.start - t) ? b : a),
    undefined,
  );

/** The next or previous clip on the same track. */
export function alongTrack(dir: 1 | -1): void {
  const cur = project.clips[ui.selection[0] ?? ''];
  if (!cur) return go(nearest(Object.values(project.clips), playhead()));
  const row = [...clipsOf(cur.trackId)].sort((a, b) => a.start - b.start);
  go(row[row.findIndex((c) => c.id === cur.id) + dir]);
}

/** The clip at the same time on the next track that has one. */
export function acrossTracks(dir: 1 | -1): void {
  const cur = project.clips[ui.selection[0] ?? ''];
  if (!cur) return go(nearest(Object.values(project.clips), playhead()));
  const tracks = trackList();
  for (let i = tracks.findIndex((t) => t.id === cur.trackId) + dir; tracks[i]; i += dir) {
    const c = nearest(clipsOf(tracks[i]?.id ?? ''), cur.start);
    if (c) return go(c);
  }
}
