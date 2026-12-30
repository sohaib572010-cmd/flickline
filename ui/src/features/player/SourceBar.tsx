// Under the player while it shows a file from the media bin: the marked part
// and what can be done with it.
import { For, Show, createSignal, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { mediaDuration } from '../../core/clips';
import { runCommand, shortcutLabel } from '../../core/commands/registry';
import { dragItem } from '../../core/dnd';
import type { MediaAsset, TimeRange } from '../../core/ipc/model';
import { dragPointer } from '../../core/pointer';
import { monitorFps, partOf, setMarks, withEnd, type Tracks } from '../../core/source';
import { seekMonitor } from '../../core/actions';
import { setUi, ui } from '../../core/store/ui';
import { t } from '../../core/i18n';
import { formatTimecode } from '../../core/time';

/** The marked part while one of its ends is dragged. */
const [held, setHeld] = createSignal<TimeRange | null>(null);

/** The marked part on the scrub bar; its ends can be dragged. */
export function SourceMarks(props: { asset: MediaAsset }): JSX.Element {
  const total = (): number => Math.max(1, mediaDuration(props.asset));
  const part = (): TimeRange => held() ?? partOf(props.asset);
  const grab = (edge: 'start' | 'end', e: PointerEvent): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    const r = (el.closest('.pscrub') as HTMLElement).getBoundingClientRect();
    const a = props.asset;
    let next: TimeRange | null = partOf(a);
    let moved = false;
    dragPointer(el, e, {
      move: (ev) => {
        moved = true;
        const t = ((ev.clientX - r.left) / Math.max(1, r.width)) * total();
        next = withEnd(a, edge, t);
        const shown = next ?? { start: 0, duration: total() };
        setHeld(shown);
        seekMonitor(edge === 'start' ? shown.start : shown.start + shown.duration - 1, true);
      },
      up: () => {
        if (!moved) return;
        void setMarks(a, next).then(() => setHeld(null));
        seekMonitor(edge === 'start' ? (next?.start ?? 0) : next ? next.start + next.duration - 1 : total());
      },
      cancel: () => setHeld(null),
    });
  };
  const handle = (edge: 'start' | 'end', at: () => number): JSX.Element => (
    <i
      class={`mark-end ${edge}`}
      style={{ left: `${(at() / total()) * 100}%` }}
      title={edge === 'start' ? t('Start of the marked part') : t('End of the marked part')}
      onPointerDown={(e) => grab(edge, e)}
    />
  );
  return (
    <Show when={props.asset.kind !== 'image'}>
      <span
        class="marked"
        classList={{ whole: !props.asset.marks && !held() }}
        style={{ left: `${(part().start / total()) * 100}%`, width: `${(part().duration / total()) * 100}%` }}
      />
      {handle('start', () => part().start)}
      {handle('end', () => part().start + part().duration)}
    </Show>
  );
}

const TRACKS: { id: Tracks; icon: IconName; label: string }[] = [
  { id: 'both', icon: 'Clapperboard', label: t('Picture and sound') },
  { id: 'video', icon: 'Film', label: t('Picture only') },
  { id: 'audio', icon: 'AudioLines', label: t('Sound only') },
];

export function SourceBar(props: { asset: MediaAsset }): JSX.Element {
  const tip = (label: string, id: string): string => {
    const k = shortcutLabel(id);
    return k ? `${label} (${k})` : label;
  };
  const tool = (icon: IconName, label: string, id: string): JSX.Element => (
    <button class="icon-btn" aria-label={label} title={tip(label, id)} onClick={() => void runCommand(id)}>
      <Icon name={icon} size={14} />
    </button>
  );
  const part = (): TimeRange => held() ?? partOf(props.asset);
  const timed = (): boolean => props.asset.kind !== 'image';
  return (
    <div class="source-bar">
      <Show when={timed()}>
        {tool('ArrowRightToLine', t('Mark the start'), 'play.setIn')}
        {tool('ArrowLeftToLine', t('Mark the end'), 'play.setOut')}
        <button
          class="icon-btn"
          aria-label={t('Clear marks')}
          title={t('Clear marks')}
          disabled={!props.asset.marks}
          onClick={() => void runCommand('play.clearRange')}
        >
          <Icon name="X" size={14} />
        </button>
        {tool('Scissors', t('New subclip from the marked part'), 'source.subclip')}
      </Show>
      <span
        class="source-grab mono"
        title={t('Drag this part onto the timeline')}
        onPointerDown={dragItem(() => ({ kind: 'media', id: props.asset.id, tracks: ui.sourceTracks }))}
      >
        <Icon name="GripVertical" size={13} />
        {formatTimecode(part().duration, monitorFps())}
      </span>
      <Show when={props.asset.kind === 'video' && props.asset.info.hasAudio}>
        <span class="seg-group" role="group" aria-label={t('What to use')}>
          <For each={TRACKS}>
            {(x) => (
              <button
                class={`icon-btn ${ui.sourceTracks === x.id ? 'active' : ''}`}
                aria-label={x.label}
                aria-pressed={ui.sourceTracks === x.id}
                title={x.label}
                onClick={() => setUi('sourceTracks', x.id)}
              >
                <Icon name={x.icon} size={14} />
              </button>
            )}
          </For>
        </span>
      </Show>
      <span class="grow" />
      <button
        class="btn sm primary"
        title={tip(t('Insert'), 'source.insert')}
        onClick={() => void runCommand('source.insert')}
      >
        {t('Insert')}
      </button>
      <button
        class="btn sm"
        title={tip(t('Put it over what is there'), 'source.overwrite')}
        onClick={() => void runCommand('source.overwrite')}
      >
        {t('Overwrite')}
      </button>
      <button
        class="btn sm"
        title={tip(t('Put it at the end'), 'source.append')}
        onClick={() => void runCommand('source.append')}
      >
        {t('Append')}
      </button>
    </div>
  );
}
