import { Show, createSignal, type JSX } from 'solid-js';
import { Menu, type MenuItem } from './Controls';
import { Icon } from './Icon';
import { RowLabel } from './rowLabel';
import { t } from '../core/i18n';
import { scrub, type ScrubTarget } from './scrub';

export type KfState = 'none' | 'animated' | 'at';

/** Inspector row: label, control, reset (↺) and keyframe (‹ ◇ ›) controls (PLAN §16.4). */
export function PropertyRow(props: {
  label: string;
  children: JSX.Element;
  inline?: boolean;
  onReset?: () => void;
  keyframe?: KfState;
  onKeyframe?: () => void;
  onPrevKf?: () => void;
  onNextKf?: () => void;
  /** Dragging the label changes this number. */
  scrub?: ScrubTarget;
  /** Right click on the row. */
  menu?: () => MenuItem[];
}): JSX.Element {
  const kf = (): JSX.Element => (
    <Show when={props.onKeyframe}>
      <span class="kf">
        <button
          aria-label={t('Previous keyframe')}
          onClick={() => props.onPrevKf?.()}
          disabled={props.keyframe === 'none'}
        >
          <Icon name="ChevronLeft" size={12} />
        </button>
        <button
          aria-label={t('Toggle keyframe')}
          aria-pressed={props.keyframe === 'at'}
          onClick={() => props.onKeyframe?.()}
        >
          <span class={`diamond ${props.keyframe === 'at' ? 'on' : props.keyframe === 'animated' ? 'half' : ''}`} />
        </button>
        <button aria-label={t('Next keyframe')} onClick={() => props.onNextKf?.()} disabled={props.keyframe === 'none'}>
          <Icon name="ChevronRight" size={12} />
        </button>
      </span>
    </Show>
  );
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const onMenu = (e: MouseEvent & { currentTarget: HTMLElement }): void => {
    if (!props.menu || e.target instanceof HTMLInputElement) return;
    e.preventDefault();
    e.stopPropagation();
    // The menu key has no pointer position.
    const r = e.currentTarget.getBoundingClientRect();
    const at = e.clientX || e.clientY ? { x: e.clientX, y: e.clientY } : { x: r.left + 14, y: r.bottom };
    setMenu({ ...at, items: props.menu() });
  };
  return (
    <div class={`prow ${props.inline ? 'inline' : ''}`} onContextMenu={onMenu}>
      <div class="head">
        <span
          class="lbl"
          classList={{ scrubs: !!props.scrub }}
          onPointerDown={(e) => props.scrub && scrub(props.scrub, e)}
        >
          {props.label}
        </span>
        <Show when={!props.inline}>
          <Show when={props.onReset}>
            <button
              class="icon-btn"
              style={{ width: '18px', height: '18px' }}
              aria-label={t('Reset {label}', { label: props.label })}
              onClick={() => props.onReset?.()}
            >
              <Icon name="RotateCcw" size={12} />
            </button>
          </Show>
          {kf()}
        </Show>
      </div>
      <div class="ctl">
        <RowLabel.Provider value={() => props.label}>{props.children}</RowLabel.Provider>
        <Show when={props.inline}>{kf()}</Show>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
