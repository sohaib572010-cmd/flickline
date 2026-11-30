// Thin overlay scroll bar for the canvas timeline (which scrolls through
// `ui.scrollX` / `ui.scrollY` rather than native overflow). Drag the thumb to
// scroll; click the track to page towards the pointer.
import type { JSX } from 'solid-js';

const MIN_THUMB = 28;

export function ScrollBar(props: {
  dir: 'h' | 'v';
  /** Track length in px. */
  length: number;
  /** Visible extent and total content extent, in px. */
  view: number;
  content: number;
  value: number;
  onScroll: (v: number) => void;
  style?: JSX.CSSProperties;
  'aria-label'?: string;
}): JSX.Element {
  const max = (): number => Math.max(0, props.content - props.view);
  const thumbLen = (): number =>
    Math.min(props.length, Math.max(MIN_THUMB, (props.length * props.view) / Math.max(1, props.content)));
  const travel = (): number => Math.max(1, props.length - thumbLen());
  const thumbPos = (): number => (max() > 0 ? (Math.min(props.value, max()) / max()) * travel() : 0);
  const coord = (e: PointerEvent): number => (props.dir === 'h' ? e.clientX : e.clientY);
  const set = (v: number): void => props.onScroll(Math.max(0, Math.min(max(), v)));

  // The timeline below handles pointer events on its body; keep ours to ourselves.
  const stop = (e: Event): void => e.stopPropagation();

  const onThumbDown = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const p0 = coord(e);
    const v0 = Math.min(props.value, max());
    const move = (ev: PointerEvent): void => {
      ev.stopPropagation();
      set(v0 + ((coord(ev) - p0) * max()) / travel());
    };
    const up = (ev: Event): void => {
      ev.stopPropagation();
      el.removeEventListener('pointermove', move);
      el.removeEventListener('lostpointercapture', up);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('lostpointercapture', up);
  };

  const onTrackDown = (e: PointerEvent): void => {
    e.stopPropagation();
    if (e.button !== 0) return;
    e.preventDefault();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const at = coord(e) - (props.dir === 'h' ? r.left : r.top);
    const page = props.view * 0.9;
    set(at < thumbPos() ? props.value - page : props.value + page);
  };

  return (
    <div
      class={`tl-scroll ${props.dir}`}
      style={{
        ...props.style,
        [props.dir === 'h' ? 'width' : 'height']: `${props.length}px`,
      }}
      role="scrollbar"
      aria-orientation={props.dir === 'h' ? 'horizontal' : 'vertical'}
      aria-valuemin={0}
      aria-valuemax={Math.round(max())}
      aria-valuenow={Math.round(Math.min(props.value, max()))}
      aria-label={props['aria-label']}
      onPointerDown={onTrackDown}
      onPointerMove={stop}
      onPointerUp={stop}
      onDblClick={stop}
      onContextMenu={stop}
    >
      <div
        class="thumb"
        style={
          props.dir === 'h'
            ? { left: `${thumbPos()}px`, width: `${thumbLen()}px` }
            : { top: `${thumbPos()}px`, height: `${thumbLen()}px` }
        }
        onPointerDown={onThumbDown}
      />
    </div>
  );
}
