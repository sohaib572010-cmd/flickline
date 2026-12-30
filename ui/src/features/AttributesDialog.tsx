// Which attributes to paste from the copied clip, or to put back to normal.
import { For, Show, createSignal, onMount, type JSX } from 'solid-js';
import { Checkbox, Dialog } from '../components/Controls';
import * as A from '../core/actions';
import { attrMask } from '../core/clips';
import type { AttrMask, Clip } from '../core/ipc/model';
import { pref, setPref } from '../core/library';
import { t } from '../core/i18n';
import { ui } from '../core/store/ui';

type Attr = keyof AttrMask;

export const ATTRS: [Attr, string][] = [
  ['transform', t('Position, scale, rotation, crop')],
  ['blend', t('Opacity and blend mode')],
  ['mask', t('Masks and background removal')],
  ['adjustment', t('Color adjustment')],
  ['filter', t('Filter')],
  ['effects', t('Effects')],
  ['animation', t('Animation')],
  ['speed', t('Speed')],
  ['audio', t('Volume, fades, audio effects')],
  ['textStyle', t('Text style')],
];

/** Whether clips of this kind have the attribute at all. */
function has(c: Pick<Clip, 'kind'>, a: Attr): boolean {
  const k = c.kind;
  switch (a) {
    case 'transform':
    case 'blend':
      return 'visual' in k;
    case 'mask':
      return 'visual' in k && k.type !== 'caption';
    case 'adjustment':
      return 'adjustment' in k;
    case 'filter':
      return k.type === 'media' || k.type === 'compound';
    case 'effects':
      return k.type === 'adjustment' || ('visual' in k && k.type !== 'caption');
    case 'animation':
      return 'animation' in k;
    case 'speed':
      return k.type === 'media';
    case 'audio':
      return k.type === 'media' || k.type === 'compound';
    case 'textStyle':
      return k.type === 'text' || k.type === 'caption';
  }
}

const [open, setOpen] = createSignal<'paste' | 'remove' | null>(null);
export const openPasteAttributes = (): void => {
  if (ui.clipboard?.kind === 'attributes') setOpen('paste');
};
export const openRemoveAttributes = (): void => {
  if (ui.selection.length) setOpen('remove');
};

function Form(props: { mode: 'paste' | 'remove' }): JSX.Element {
  // The dialog is made anew each time.
  // eslint-disable-next-line solid/reactivity
  const paste = props.mode === 'paste';
  const clips = A.selectedClips();
  const source = paste ? (JSON.parse(ui.clipboard?.json ?? 'null') as Clip | null) : null;
  const usable = ATTRS.filter(([a]) => clips.some((c) => has(c, a)) && (!source || has(source, a)));
  const key = paste ? 'attrs.paste' : 'attrs.remove';
  const last = pref(key, paste ? ATTRS.map(([a]) => a).join() : '').split(',');
  const [on, setOn] = createSignal<string[]>(usable.map(([a]) => a).filter((a) => last.includes(a)));
  const toggle = (a: string): void => void setOn((l) => (l.includes(a) ? l.filter((x) => x !== a) : [...l, a]));
  let body!: HTMLDivElement;
  onMount(() => body.querySelector('button')?.focus());
  const close = (): void => void setOpen(null);
  const apply = (): void => {
    const mask = { ...attrMask(false), ...Object.fromEntries(on().map((a) => [a, true])) };
    setPref(key, on().join());
    close();
    void (paste ? A.pasteAttributes(mask) : A.removeAttributes(mask));
  };
  return (
    <Dialog
      title={paste ? t('Paste attributes') : t('Remove attributes')}
      width={360}
      onClose={close}
      footer={
        <>
          <button
            class="btn"
            style={{ 'margin-inline-end': 'auto' }}
            onClick={() => setOn(on().length === usable.length ? [] : usable.map(([a]) => a))}
          >
            {on().length === usable.length ? t('None') : t('All')}
          </button>
          <button class="btn" onClick={close}>
            {t('Cancel')}
          </button>
          <button class="btn primary" disabled={!on().length} onClick={apply}>
            {paste ? t('Paste') : t('Remove')}
          </button>
        </>
      }
    >
      <div
        ref={body}
        class="attr-list"
        onKeyDown={(e) => {
          if (e.key === 'Escape') close();
          else if (e.key === 'Enter' && on().length) apply();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      >
        <Show when={source}>{(s) => <div class="hint">{t('From “{name}”', { name: s().name })}</div>}</Show>
        <For each={usable}>
          {([a, label]) => <Checkbox value={on().includes(a)} label={label} onChange={() => toggle(a)} />}
        </For>
      </div>
    </Dialog>
  );
}

export function AttributesDialog(): JSX.Element {
  return (
    <Show when={open()} keyed>
      {(m) => <Form mode={m} />}
    </Show>
  );
}
