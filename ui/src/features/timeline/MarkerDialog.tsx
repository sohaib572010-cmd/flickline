// Editing one marker, and the list of all of them.
import { For, Show, createSignal, onMount, type JSX } from 'solid-js';
import { Dialog } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { run, seek } from '../../core/actions';
import type { Marker } from '../../core/ipc/model';
import { fps, project } from '../../core/store/project';
import { toast } from '../../core/store/ui';
import { formatTimecode, parseTimecode } from '../../core/time';
import { t } from '../../core/i18n';
import { LABEL_COLORS } from './labels';

const [open, setOpen] = createSignal<{ id: string } | 'list' | null>(null);
export const editMarker = (id: string): void => void setOpen({ id });
export const listMarkers = (): void => void setOpen('list');

export function MarkerDialogs(): JSX.Element {
  const one = (): Marker | undefined => {
    const o = open();
    return o && o !== 'list' ? project.markers.find((m) => m.id === o.id) : undefined;
  };
  return (
    <>
      <Show when={one()} keyed>
        {(m) => <MarkerDialog marker={m} />}
      </Show>
      <Show when={open() === 'list'}>
        <MarkerList />
      </Show>
    </>
  );
}

function MarkerDialog(props: { marker: Marker }): JSX.Element {
  // The dialog is made anew for every marker.
  // eslint-disable-next-line solid/reactivity
  const m = { ...props.marker };
  const [color, setColor] = createSignal(m.color);
  let label!: HTMLInputElement;
  let note!: HTMLTextAreaElement;
  let time!: HTMLInputElement;
  let length!: HTMLInputElement;
  onMount(() => {
    label.focus();
    label.select();
  });
  const close = (): void => void setOpen(null);
  const save = (): void => {
    const at = parseTimecode(time.value, fps());
    const duration = parseTimecode(length.value, fps());
    if (at === null || duration === null) {
      toast(t('Times are written like 00:00:05:12'), 'error');
      return;
    }
    close();
    void run({
      type: 'updateMarker',
      marker: { ...m, time: at, duration, color: color(), label: label.value.trim(), note: note.value.trim() },
    });
  };
  return (
    <Dialog
      title={t('Marker')}
      width={380}
      onClose={close}
      footer={
        <>
          <button
            class="btn danger"
            style={{ 'margin-inline-end': 'auto' }}
            onClick={() => {
              close();
              void run({ type: 'removeMarker', id: m.id });
            }}
          >
            {t('Delete')}
          </button>
          <button class="btn" onClick={close}>
            {t('Cancel')}
          </button>
          <button class="btn primary" onClick={save}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div
        class="marker-form"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            close();
          } else if (e.key === 'Enter' && (e.target !== note || e.ctrlKey)) {
            e.preventDefault();
            save();
          }
        }}
      >
        <label>
          {t('Name')}
          <input ref={label} class="field" dir="auto" value={m.label} />
        </label>
        <label>
          {t('Note')}
          <textarea ref={note} class="field" dir="auto" rows={3} value={m.note ?? ''} />
        </label>
        <div class="two">
          <label>
            {t('Time')}
            <input ref={time} class="field mono" value={formatTimecode(m.time, fps())} />
          </label>
          <label>
            {t('Length')}
            <input ref={length} class="field mono" value={formatTimecode(m.duration ?? 0, fps())} />
          </label>
        </div>
        <Swatches value={color()} onPick={setColor} />
      </div>
    </Dialog>
  );
}

export function Swatches(props: { value: string | null; onPick: (c: string) => void }): JSX.Element {
  return (
    <div class="swatches" role="radiogroup" aria-label={t('Colour')}>
      <For each={LABEL_COLORS}>
        {(c) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.value === c.value}
            aria-label={c.name}
            title={c.name}
            class={props.value === c.value ? 'on' : ''}
            style={{ background: c.value }}
            onClick={() => props.onPick(c.value)}
          />
        )}
      </For>
    </div>
  );
}

function MarkerList(): JSX.Element {
  const [q, setQ] = createSignal('');
  const shown = (): Marker[] => {
    const words = q().trim().toLowerCase();
    return project.markers.filter((m) => `${m.label} ${m.note ?? ''}`.toLowerCase().includes(words));
  };
  return (
    <Dialog title={t('Markers')} width={440} onClose={() => setOpen(null)}>
      <input
        class="field marker-search"
        placeholder={t('Search markers')}
        value={q()}
        onInput={(e) => setQ(e.currentTarget.value)}
      />
      <div class="marker-list">
        <For
          each={shown()}
          fallback={<div class="muted">{q() ? t('Nothing found') : t('No markers yet: press M')}</div>}
        >
          {(m) => (
            <div class="marker-row">
              <button class="go" onClick={() => seek(m.time)} title={t('Go to marker')}>
                <i style={{ background: m.color }} />
                <span class="mono">{formatTimecode(m.time, fps())}</span>
                <span class="trunc" dir="auto">
                  {m.label || t('Marker')}
                </span>
              </button>
              <button class="icon-btn sm" aria-label={t('Edit marker')} onClick={() => editMarker(m.id)}>
                <Icon name="Pencil" size={12} />
              </button>
              <button
                class="icon-btn sm"
                aria-label={t('Delete marker')}
                onClick={() => void run({ type: 'removeMarker', id: m.id })}
              >
                <Icon name="Trash2" size={12} />
              </button>
            </div>
          )}
        </For>
      </div>
    </Dialog>
  );
}
