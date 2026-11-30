import { Show, type JSX } from 'solid-js';
import { Icon } from './Icon';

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
}): JSX.Element {
  const kf = (): JSX.Element => (
    <Show when={props.onKeyframe}>
      <span class="kf">
        <button aria-label="Previous keyframe" onClick={() => props.onPrevKf?.()} disabled={props.keyframe === 'none'}>
          <Icon name="ChevronLeft" size={12} />
        </button>
        <button aria-label="Toggle keyframe" onClick={() => props.onKeyframe?.()}>
          <span class={`diamond ${props.keyframe === 'at' ? 'on' : props.keyframe === 'animated' ? 'half' : ''}`} />
        </button>
        <button aria-label="Next keyframe" onClick={() => props.onNextKf?.()} disabled={props.keyframe === 'none'}>
          <Icon name="ChevronRight" size={12} />
        </button>
      </span>
    </Show>
  );
  return (
    <div class={`prow ${props.inline ? 'inline' : ''}`}>
      <div class="head">
        <span class="lbl">{props.label}</span>
        <Show when={!props.inline}>
          <Show when={props.onReset}>
            <button
              class="icon-btn"
              style={{ width: '18px', height: '18px' }}
              aria-label={`Reset ${props.label}`}
              onClick={() => props.onReset?.()}
            >
              <Icon name="RotateCcw" size={12} />
            </button>
          </Show>
          {kf()}
        </Show>
      </div>
      <div class="ctl">
        {props.children}
        <Show when={props.inline}>{kf()}</Show>
      </div>
    </div>
  );
}
