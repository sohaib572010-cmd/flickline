// The column of track headers. One DOM node per track for as long as the
// track exists: only its place changes, so focus, hover and drags survive edits.
import { mainTimeline } from '../../core/scope';
import { For, Show, createSignal, onMount, type JSX } from 'solid-js';
import type { MenuItem } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import * as A from '../../core/actions';
import { t } from '../../core/i18n';
import type { Command, TrackKind } from '../../core/ipc/model';
import { beginLive } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { project, type TrackState } from '../../core/store/project';
import { setUi } from '../../core/store/ui';
import { capitalize } from '../../core/util';
import { MAX_TRACK_H, MIN_TRACK_H, RULER_H, TRACK_GAP, rowH } from './geometry';
import { useFx } from './gestures/run';
import { trackMenu } from './menus';
import type { Tl } from './view';

const ICONS: Record<TrackKind, IconName> = {
  video: 'Film',
  audio: 'Music',
  text: 'Type',
  sticker: 'Sticker',
  effect: 'Sparkles',
  filter: 'Aperture',
  adjustment: 'SlidersHorizontal',
  caption: 'Captions',
};

type Flags = Extract<Command, { type: 'setTrackFlags' }>['flags'];
const setFlags = (id: string, flags: Flags): void => void A.run({ type: 'setTrackFlags', id, flags });

export function Headers(props: {
  tl: Tl;
  onMenu: (m: { x: number; y: number; items: MenuItem[] }) => void;
}): JSX.Element {
  return (
    <div class="tl-headers">
      <For each={project.trackOrder}>{(id) => <Header id={id} tl={props.tl} onMenu={props.onMenu} />}</For>
    </div>
  );
}

function Header(props: {
  id: string;
  tl: Tl;
  onMenu: (m: { x: number; y: number; items: MenuItem[] }) => void;
}): JSX.Element {
  const [renaming, setRenaming] = createSignal(false);
  const tr = (): TrackState | undefined => project.tracks[props.id];
  const row = (): ReturnType<Tl['row']> => props.tl.row(props.id);
  const kind = (): TrackKind => tr()?.kind ?? 'video';
  const name = (): string => tr()?.name || (tr()?.isMain ? t('Main') : t(capitalize(kind())));
  const menu = (e: MouseEvent): void => {
    e.preventDefault();
    e.stopPropagation();
    props.onMenu({ x: e.clientX, y: e.clientY, items: trackMenu(props.id, () => setRenaming(true)) });
  };

  /** Follows a press on the header until it is let go or abandoned. */
  const follow = (
    e: PointerEvent,
    o: { move: (e: PointerEvent) => void; done: () => void; cancel: () => void },
  ): void => {
    let over = false;
    const end = (f: () => void) => (): void => {
      if (over) return;
      over = true;
      window.removeEventListener('keydown', key, true);
      f();
    };
    const cancel = end(o.cancel);
    const key = (k: KeyboardEvent): void => {
      if (k.key !== 'Escape') return;
      k.preventDefault();
      k.stopImmediatePropagation();
      cancel();
    };
    window.addEventListener('keydown', key, true);
    dragPointer(e.currentTarget as HTMLElement, e, {
      move: (m) => {
        if (!over) o.move(m);
      },
      up: end(o.done),
      cancel,
    });
  };

  const reorder = (e: PointerEvent): void => {
    if (e.button !== 0 || (e.target as Element).closest('button, input, .grip')) return;
    const { tl, id } = props;
    const fx = useFx(tl);
    let index: number | null = null;
    follow(e, {
      move(m) {
        if (index === null && Math.abs(m.clientY - e.clientY) < 5) return;
        const y = m.clientY - tl.el.getBoundingClientRect().top;
        const rows = tl.rows();
        const main = rows.findIndex((r) => r.isMain);
        const from = rows.findIndex((r) => r.id === id);
        // Pictures stay above the main track, sound below it.
        const [lo, hi] = kind() === 'audio' ? [main + 1, rows.length] : [0, main];
        let to = rows.findIndex((r) => y < r.y + rowH(r) / 2);
        if (to < 0) to = rows.length;
        to = Math.max(lo, Math.min(hi, to));
        index = to > from ? to - 1 : to;
        const next = rows[to];
        const last = rows[rows.length - 1];
        const line = next ? next.y - TRACK_GAP / 2 : last ? last.y + rowH(last) + TRACK_GAP / 2 : null;
        fx.set({ insertY: line, insertLabel: name() });
      },
      done() {
        fx.clear();
        if (index !== null && index !== project.trackOrder.indexOf(id)) void A.run({ type: 'reorderTrack', id, index });
      },
      cancel: () => fx.clear(),
    });
  };

  const resize = (e: PointerEvent): void => {
    const r = row();
    if (e.button !== 0 || !r) return;
    e.stopPropagation();
    const { id } = props;
    const h0 = r.h;
    const edit = beginLive(t('Track height'));
    follow(e, {
      move(m) {
        const height = Math.round(Math.max(MIN_TRACK_H, Math.min(MAX_TRACK_H, h0 + m.clientY - e.clientY)));
        edit.update([{ type: 'setTrackFlags', id, flags: { height } }], { overrides: { [id]: { height } } });
      },
      done: () => void edit.commit(),
      cancel: () => edit.cancel(),
    });
  };

  const flag = (
    key: 'locked' | 'hidden' | 'muted' | 'solo',
    label: string,
    on: IconName,
    off: IconName,
  ): JSX.Element => (
    <button
      class={`icon-btn sm ${tr()?.[key] ? 'on' : ''}`}
      aria-label={label}
      aria-pressed={!!tr()?.[key]}
      title={label}
      onClick={() => setFlags(props.id, { [key]: !tr()?.[key] })}
    >
      <Icon name={tr()?.[key] ? on : off} size={12} />
    </button>
  );

  return (
    <Show when={tr()}>
      <div
        class="tl-head"
        classList={{ main: !!tr()?.isMain, tall: (row()?.h ?? 0) >= 44 }}
        style={{ top: `${(row()?.y ?? 0) - RULER_H}px`, height: `${row()?.h ?? 0}px` }}
        onPointerDown={(e) => {
          e.stopPropagation();
          reorder(e);
        }}
        onContextMenu={menu}
        onDblClick={(e) => {
          e.stopPropagation();
          if (!e.target.closest('button, .grip')) setRenaming(true);
        }}
      >
        <Show when={tr()?.color}>{(c) => <i class="colour" style={{ background: c() }} />}</Show>
        <Show
          when={!renaming()}
          fallback={
            <NameField
              value={tr()?.name ?? ''}
              onDone={(v) => {
                setRenaming(false);
                if (v !== null && v !== (tr()?.name ?? '')) setFlags(props.id, { name: v });
              }}
            />
          }
        >
          <span class="who" title={name()}>
            <Icon name={ICONS[kind()]} size={13} />
            <span class="trunc" dir="auto">
              {name()}
            </span>
          </span>
        </Show>
        <span class="flags">
          {flag('locked', t('Lock track'), 'Lock', 'LockOpen')}
          <Show when={kind() !== 'audio'}>{flag('hidden', t('Hide track'), 'EyeOff', 'Eye')}</Show>
          <Show when={kind() === 'audio' || kind() === 'video'}>
            {flag('muted', t('Mute track'), 'VolumeX', 'Volume2')}
            {flag('solo', t('Solo track'), 'Headphones', 'Headphones')}
          </Show>
          <button class="icon-btn sm" aria-label={t('Track menu')} onClick={menu}>
            <Icon name="Ellipsis" size={12} />
          </button>
        </span>
        <Show when={tr()?.isMain}>
          <button
            class="cover"
            onClick={() => void mainTimeline().then(() => setUi('dialog', 'cover'))}
            title={t('Edit project cover')}
          >
            <Icon name="Pencil" size={11} />
            {t('Cover')}
          </button>
        </Show>
        <div
          class="grip"
          title={t('Drag to change the height')}
          onPointerDown={resize}
          onDblClick={() => setFlags(props.id, { height: 0 })}
        />
      </div>
    </Show>
  );
}

function NameField(props: { value: string; onDone: (v: string | null) => void }): JSX.Element {
  let el!: HTMLInputElement;
  let done = false;
  const finish = (v: string | null): void => {
    if (done) return;
    done = true;
    props.onDone(v);
  };
  onMount(() => {
    el.focus();
    el.select();
  });
  return (
    <input
      ref={el}
      class="field name"
      aria-label={t('Track name')}
      dir="auto"
      value={props.value}
      onPointerDown={(e) => e.stopPropagation()}
      onBlur={() => finish(el.value.trim())}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Enter') finish(el.value.trim());
        else if (e.key === 'Escape') finish(null);
      }}
    />
  );
}
