// Crop mode (PLAN §17.1): edit the selected media clip's normalized crop rect
// on the full source frame, with ratio presets, straighten and reset. The edit
// is applied as a single command on confirm (one undo step).
import { For, Show, createSignal, untrack, type JSX } from 'solid-js';
import { Dialog } from '../../components/Controls';
import { Slider } from '../../components/Slider';
import { api } from '../../core/ipc';
import type { Rect } from '../../core/ipc/model';
import { run } from '../../core/actions';
import { project, type ClipState } from '../../core/store/project';
import { clamp } from '../../core/util';

export const CROP_RATIOS: { id: string | null; label: string; value: number | null }[] = [
  { id: null, label: 'Free', value: null },
  { id: '16:9', label: '16:9', value: 16 / 9 },
  { id: '9:16', label: '9:16', value: 9 / 16 },
  { id: '1:1', label: '1:1', value: 1 },
  { id: '4:3', label: '4:3', value: 4 / 3 },
  { id: '3:4', label: '3:4', value: 3 / 4 },
  { id: '2.35:1', label: '2.35:1', value: 2.35 },
];

const MIN = 0.05;

/**
 * Largest rect with pixel aspect `ratio` centred on `r` that fits in the unit
 * square. `srcAspect` is the source width/height, since `r` is normalized.
 */
export function fitRatio(r: Rect, ratio: number, srcAspect: number): Rect {
  const k = ratio / srcAspect; // required normalized w/h
  let w = r.w;
  let h = w / k;
  if (h > r.h) {
    h = r.h;
    w = h * k;
  }
  if (w > 1) {
    w = 1;
    h = w / k;
  }
  if (h > 1) {
    h = 1;
    w = h * k;
  }
  const cx = r.x + r.w / 2;
  const cy = r.y + r.h / 2;
  return { x: clamp(cx - w / 2, 0, 1 - w), y: clamp(cy - h / 2, 0, 1 - h), w, h };
}

type Handle = 'move' | 'nw' | 'ne' | 'sw' | 'se';

/**
 * Applies a drag of (`dx`, `dy`) (normalized units) on `handle` to `r0`,
 * clamped to the unit square, honouring a locked pixel aspect when given.
 */
export function dragRect(
  r0: Rect,
  handle: Handle,
  dx: number,
  dy: number,
  ratio: number | null,
  srcAspect: number,
): Rect {
  if (handle === 'move') return { ...r0, x: clamp(r0.x + dx, 0, 1 - r0.w), y: clamp(r0.y + dy, 0, 1 - r0.h) };
  const west = handle === 'nw' || handle === 'sw';
  const north = handle === 'nw' || handle === 'ne';
  // Opposite (fixed) corner.
  const fx = west ? r0.x + r0.w : r0.x;
  const fy = north ? r0.y + r0.h : r0.y;
  let mx = clamp((west ? r0.x : r0.x + r0.w) + dx, 0, 1);
  let my = clamp((north ? r0.y : r0.y + r0.h) + dy, 0, 1);
  let w = Math.max(MIN, Math.abs(mx - fx));
  let h = Math.max(MIN, Math.abs(my - fy));
  if (ratio !== null) {
    const k = ratio / srcAspect;
    if (w / h > k) w = h * k;
    else h = w / k;
    // Keep inside the frame from the fixed corner.
    const maxW = west ? fx : 1 - fx;
    const maxH = north ? fy : 1 - fy;
    if (w > maxW) {
      w = maxW;
      h = w / k;
    }
    if (h > maxH) {
      h = maxH;
      w = h * k;
    }
  }
  mx = west ? fx - w : fx + w;
  my = north ? fy - h : fy + h;
  return { x: Math.min(fx, mx), y: Math.min(fy, my), w, h };
}

export function CropDialog(props: { clipId: string; onClose: () => void }): JSX.Element {
  const clip = (): ClipState | undefined => project.clips[props.clipId];
  // Snapshot of the starting crop (read once, untracked); edits stay local until confirmed.
  const s0 = untrack((): { rect: Rect; ratio: string | null; rotation: number } => {
    const k = clip()?.kind;
    return k?.type === 'media'
      ? { rect: { ...k.visual.crop.rect }, ratio: k.visual.crop.ratio, rotation: k.visual.crop.rotation }
      : { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 };
  });
  const [rect, setRect] = createSignal<Rect>(s0.rect);
  const [ratioId, setRatioId] = createSignal<string | null>(s0.ratio);
  const [rotation, setRotation] = createSignal(s0.rotation);
  const media = (): ReturnType<typeof mediaOf> => mediaOf(clip());
  const srcAspect = (): number => {
    const m = media();
    return m?.info.width && m.info.height ? m.info.width / m.info.height : 16 / 9;
  };
  const ratioValue = (): number | null => CROP_RATIOS.find((r) => r.id === ratioId())?.value ?? null;
  let stage!: HTMLDivElement;

  const startDrag = (e: PointerEvent, handle: Handle): void => {
    e.preventDefault();
    e.stopPropagation();
    if (e.currentTarget instanceof Element) e.currentTarget.setPointerCapture(e.pointerId);
    const r0 = rect();
    const box = stage.getBoundingClientRect();
    const x0 = e.clientX;
    const y0 = e.clientY;
    const target = e.currentTarget;
    const move = (ev: PointerEvent): void => {
      setRect(
        dragRect(r0, handle, (ev.clientX - x0) / box.width, (ev.clientY - y0) / box.height, ratioValue(), srcAspect()),
      );
    };
    const up = (): void => {
      target?.removeEventListener('pointermove', move as EventListener);
      target?.removeEventListener('pointerup', up);
    };
    target?.addEventListener('pointermove', move as EventListener);
    target?.addEventListener('pointerup', up);
  };

  const chooseRatio = (id: string | null): void => {
    setRatioId(id);
    const v = CROP_RATIOS.find((r) => r.id === id)?.value ?? null;
    if (v !== null) setRect(fitRatio(rect(), v, srcAspect()));
  };

  const confirm = async (): Promise<void> => {
    const c = clip();
    if (c?.kind.type === 'media') {
      const r = rect();
      const round = (v: number): number => Math.round(v * 10000) / 10000;
      await run({
        type: 'setClipProps',
        id: c.id,
        patch: {
          kind: {
            visual: {
              crop: {
                rect: { x: round(r.x), y: round(r.y), w: round(r.w), h: round(r.h) },
                ratio: ratioId(),
                rotation: rotation(),
              },
            },
          },
        },
      });
    }
    props.onClose();
  };

  const poster = (): string | null => {
    const m = media();
    return m ? api().posterUrl(m) : null;
  };
  const pct = (v: number): string => `${v * 100}%`;

  return (
    <Dialog
      title="Crop"
      onClose={props.onClose}
      width={720}
      footer={
        <>
          <button
            class="btn"
            onClick={() => {
              setRect({ x: 0, y: 0, w: 1, h: 1 });
              setRatioId(null);
              setRotation(0);
            }}
          >
            Reset
          </button>
          <span style={{ flex: 1 }} />
          <button class="btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button class="btn primary" onClick={() => void confirm()}>
            Confirm
          </button>
        </>
      }
    >
      <Show
        when={clip()?.kind.type === 'media'}
        fallback={<div class="hint">Select a video or image clip to crop.</div>}
      >
        <div class="crop-wrap">
          <div
            ref={stage}
            class="crop-stage"
            style={{
              'aspect-ratio': String(srcAspect()),
              'background-image': poster() ? `url("${poster() ?? ''}")` : undefined,
              transform: `rotate(${rotation()}deg)`,
            }}
          >
            <div
              class="crop-rect"
              style={{ left: pct(rect().x), top: pct(rect().y), width: pct(rect().w), height: pct(rect().h) }}
              onPointerDown={(e) => startDrag(e, 'move')}
            >
              <For each={[1, 2]}>
                {(i) => (
                  <>
                    <span class="third v" style={{ left: `${(i * 100) / 3}%` }} />
                    <span class="third h" style={{ top: `${(i * 100) / 3}%` }} />
                  </>
                )}
              </For>
              <For each={['nw', 'ne', 'sw', 'se'] as const}>
                {(h) => <span class={`crop-handle ${h}`} onPointerDown={(e) => startDrag(e, h)} />}
              </For>
            </div>
          </div>
        </div>
        <div class="crop-tools">
          <For each={CROP_RATIOS}>
            {(r) => (
              <button class={`chip ${ratioId() === r.id ? 'on' : ''}`} onClick={() => chooseRatio(r.id)}>
                {r.label}
              </button>
            )}
          </For>
          <span class="muted" style={{ 'margin-left': '12px' }}>
            Straighten
          </span>
          <Slider value={rotation()} min={-45} max={45} step={0.5} onInput={setRotation} aria-label="Straighten" />
          <span class="mono" style={{ width: '44px' }}>
            {rotation().toFixed(1)}°
          </span>
        </div>
      </Show>
    </Dialog>
  );
}

function mediaOf(c: ClipState | undefined): (typeof project.media)[string] | undefined {
  return c?.kind.type === 'media' ? project.media[c.kind.media] : undefined;
}
