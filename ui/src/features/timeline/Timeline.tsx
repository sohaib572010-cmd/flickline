// The timeline: three canvases (ruler and lanes, clips, what moves on top)
// with DOM headers beside them. What a press does is decided in `pick.ts`.
import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { unwrap } from 'solid-js/store';
import { Menu, type MenuItem } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import * as A from '../../core/actions';
import { runCommand } from '../../core/commands/registry';
import { openScope } from '../../core/scope';
import { syncOffset } from '../../core/avsync';
import { registerZone } from '../../core/dnd';
import { t } from '../../core/i18n';
import { api } from '../../core/ipc';
import { live, livePreview, liveVersion } from '../../core/live';
import { allKeyframeTimes, animatedProps, type AnimF } from '../../core/props';
import { playhead, playing, setSkim, skim } from '../../core/store/playback';
import { duration, fps, project, trackList, type ClipState } from '../../core/store/project';
import { select, setUi, ui } from '../../core/store/ui';
import { spoken } from '../../core/clipNav';
import { pixelRatio } from '../../core/scale';
import { textSession } from '../../core/textSession';
import { themeVersion } from '../../core/theme';
import { FLICKS_PER_SECOND, fpsValue } from '../../core/time';
import { installBenchHook, lastBreakdown } from './bench';
import { timelineZone } from './drop';
import {
  HEADER_W,
  RULER_H,
  SCROLLBAR,
  layoutTracks,
  rowH,
  timeToX,
  wheelDelta,
  xToTime,
  type LayoutTrack,
} from './geometry';
import { keysOf } from './gestures/keyframes';
import { panGesture } from './gestures/ruler';
import { abortGesture, gestureRunning, pointOf, runGesture } from './gestures/run';
import { Headers } from './Headers';
import { MarkerDialogs } from './MarkerDialog';
import { renderedRanges } from '../../core/rendered';
import { filmstripOf, onVisuals, waveOf } from './media';
import { clipMenu, emptyMenu, keyMenu, markerMenu } from './menus';
import { pick } from './pick';
import { drawBackground, drawClips, drawOverlay, setupCanvas, type ClipLook, type View } from './render';
import { ScrollBar } from './ScrollBar';
import { Glide, shownPreview, shownProject, type Shown } from './shown';
import './timeline.css';
import { Toolbar } from './Toolbar';
import type { Fx, Tl } from './view';

const calm = window.matchMedia?.('(prefers-reduced-motion: reduce)');

export function Timeline(): JSX.Element {
  let wrap!: HTMLDivElement;
  let bg!: HTMLCanvasElement;
  let content!: HTMLCanvasElement;
  let overlay!: HTMLCanvasElement;
  const [size, setSize] = createSignal({ w: 800, h: 300 });
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [frameMs, setFrameMs] = createSignal(0);
  const dirty = { bg: true, content: true };
  let raf = 0;
  let fx: Fx = {};
  let hoverVolume: string | null = null;

  // ---------------------------------------------------------------- layout

  /** Tracks are laid out above the horizontal bar so that it never covers a clip. */
  const areaH = (): number => Math.max(RULER_H + 1, size().h - SCROLLBAR);
  const tracks = createMemo(() => {
    const lanes = new Map<string, number>();
    for (const id of ui.expanded) {
      const c = project.clips[id];
      if (c) lanes.set(c.trackId, Math.max(lanes.get(c.trackId) ?? 0, animatedProps(c).length));
    }
    return trackList().map((tr) => ({
      id: tr.id,
      kind: tr.kind,
      isMain: tr.isMain,
      height: (live.overrides[tr.id]?.height as number | undefined) ?? tr.height ?? null,
      lanes: lanes.get(tr.id) ?? 0,
    }));
  });
  const layout = createMemo(() => layoutTracks(tracks(), areaH(), ui.scrollY));
  const rows = (): LayoutTrack[] => layout().tracks;
  const byId = createMemo(() => new Map(rows().map((r) => [r.id, r])));
  const shown = createMemo<Shown>(
    on([livePreview, rows, () => project.version, () => project.id], ([p, r]) =>
      p ? shownPreview(project, p, r) : shownProject(project),
    ),
  );

  const maxScrollY = createMemo(() => Math.max(0, layout().contentH + 20 - (areaH() - RULER_H)));
  const vScrollable = (): boolean => maxScrollY() > 0;
  const hView = (): number => Math.max(1, size().w - HEADER_W - (vScrollable() ? SCROLLBAR : 0));
  /** The project plus half a screen of room past its end. */
  const hContent = (): number =>
    Math.max((duration() / FLICKS_PER_SECOND) * ui.pxPerSec + hView() * 0.5, ui.scrollX + hView(), hView());
  const scrollX = (v: number): void => setUi('scrollX', Math.max(0, Math.min(hContent() - hView(), v)));
  const scrollY = (v: number): void => setUi('scrollY', Math.max(0, Math.min(maxScrollY(), v)));
  createEffect(() => A.setTimelineViewportWidth(hView()));
  // Removing tracks or growing the panel must not strand empty room at the top.
  createEffect(
    on(maxScrollY, (m) => {
      if (ui.scrollY > m) setUi('scrollY', m);
    }),
  );

  const schedule = (): void => {
    if (!raf) raf = requestAnimationFrame(paint);
  };
  const redraw = (): void => {
    dirty.content = true;
    schedule();
  };
  const tl: Tl = {
    get el() {
      return wrap;
    },
    size,
    rows,
    row: (id) => byId().get(id),
    shown,
    xOf: (time) => timeToX(time, ui.pxPerSec, ui.scrollX),
    timeAt: (x) => xToTime(x, ui.pxPerSec, ui.scrollX),
    paint(what) {
      if (what !== 'overlay') dirty.content = true;
      schedule();
    },
    get fx() {
      return fx;
    },
    set fx(v) {
      if (v.marker !== fx.marker) dirty.bg = true;
      fx = v;
      schedule();
    },
    // A gesture may go past the end of the project.
    setScroll: (x, y) => setUi({ scrollX: Math.max(0, x), scrollY: Math.max(0, Math.min(maxScrollY(), y)) }),
  };

  // ---------------------------------------------------------------- painting

  const glide = new Glide();
  let previewed = -Infinity;
  // Looked up once per clip and revision: drawing must not walk every property.
  let keyCache = new WeakMap<object, number[]>();
  const keyTimes = (c: ClipState): number[] => {
    let k = keyCache.get(c.kind);
    if (!k) keyCache.set(c.kind, (k = allKeyframeTimes(c)));
    return k;
  };
  const lanesOf = (c: ClipState): { label: string; keys: { t: number; on: boolean }[] }[] =>
    ui.expanded.includes(c.id)
      ? animatedProps(c).map((a) => ({
          label: a.label,
          keys: keysOf(c, a.path).map((k) => ({
            t: k.t,
            on: ui.selectedKeys.some((s) => s.id === k.id && s.path === a.path && s.clip === c.id),
          })),
        }))
      : [];
  /** What a running gesture (here, in the inspector or on the picture) shows on a clip. */
  const look = (c: ClipState): ClipLook | null => {
    const v = live.overrides[c.id];
    if (!v) return null;
    const out: ClipLook = {};
    const vol = v['kind.audio.volumeDb'];
    const [fi, fo] = [v['kind.audio.fadeIn'], v['kind.audio.fadeOut']];
    const text = v['kind.content'] ?? v['kind.text'];
    if (typeof vol === 'number') out.volume = { base: vol };
    else if (vol && typeof vol === 'object') out.volume = vol as AnimF;
    if (typeof fi === 'number') out.fadeIn = fi;
    if (typeof fo === 'number') out.fadeOut = fo;
    if (typeof text === 'string') out.text = text;
    return out;
  };

  const paint = (): void => {
    raf = 0;
    const t0 = performance.now();
    const v: View = {
      w: size().w,
      h: size().h,
      pxPerSec: ui.pxPerSec,
      scrollX: ui.scrollX,
      dpr: pixelRatio(),
    };
    const p = unwrap(project);
    if (dirty.bg) {
      const ctx = setupCanvas(bg, v);
      const markers = fx.marker ? p.markers.map((m) => (m.id === fx.marker?.id ? fx.marker : m)) : p.markers;
      if (ctx) drawBackground(ctx, v, rows(), fpsValue(fps()), markers, [ui.inPoint, ui.outPoint], renderedRanges());
      dirty.bg = false;
    }
    const t1 = performance.now();
    lastBreakdown.bg = t1 - t0;
    if (dirty.content) {
      dirty.content = false;
      const ctx = setupCanvas(content, v);
      if (livePreview()) previewed = t0;
      glide.enabled = t0 - previewed < 150 && !calm?.matches;
      glide.busy = false;
      if (ctx)
        drawClips(ctx, {
          view: v,
          rows: rows(),
          tracks: p.tracks,
          shown: shown(),
          selection: new Set(ui.selection),
          selectedTransition: ui.selectedTransition,
          fx,
          fps: fps(),
          media: (id) => {
            const m = p.media[id];
            return m
              ? {
                  kind: m.kind,
                  missing: m.status !== 'ok',
                  hasAudio: m.info.hasAudio,
                  length: m.kind === 'image' ? null : m.info.duration,
                }
              : null;
          },
          strip: filmstripOf,
          wave: waveOf,
          waveDb: ui.waveDb,
          keys: keyTimes,
          lanes: lanesOf,
          startOf: (c) => glide.at(c.id, c.start, t0, !!fx.held?.has(c.id)),
          look,
          offset: syncOffset,
          hoverVolume,
        });
      if (glide.busy) redraw();
    }
    const t2 = performance.now();
    lastBreakdown.content = t2 - t1;
    const o = setupCanvas(overlay, v);
    if (o) drawOverlay(o, v, { playhead: playhead(), skimmer: skim(), fx, rows: rows() });
    lastBreakdown.overlay = performance.now() - t2;
    if (ui.debugOverlay || import.meta.env.VITE_BENCH) setFrameMs(performance.now() - t0);
  };

  createEffect(
    on([() => project.version, () => project.id], () => {
      keyCache = new WeakMap();
      dirty.bg = true;
      redraw();
    }),
  );
  createEffect(
    on(
      [
        rows,
        () => ui.pxPerSec,
        () => ui.scrollX,
        size,
        () => ui.inPoint,
        () => ui.outPoint,
        themeVersion,
        () => project.markers.length,
        renderedRanges,
      ],
      () => {
        dirty.bg = true;
        redraw();
      },
    ),
  );
  createEffect(
    on(
      [
        () => ui.selection,
        () => ui.selectedTransition,
        () => ui.selectedKeys,
        () => ui.expanded,
        livePreview,
        liveVersion,
      ],
      redraw,
    ),
  );
  createEffect(on([playhead, skim], schedule));

  // ---------------------------------------------------------------- following the playhead

  createEffect(
    on(playhead, (now) => {
      if (ui.follow === 'off' || gestureRunning()) return;
      const x = (now / FLICKS_PER_SECOND) * ui.pxPerSec;
      const at = x - ui.scrollX;
      if (playing() && ui.follow === 'smooth') setUi('scrollX', Math.max(0, x - hView() / 2));
      else if (at > hView() - 30) setUi('scrollX', playing() ? x - hView() * 0.1 : x - hView() * 0.7);
      else if (at < 0) setUi('scrollX', Math.max(0, x - (playing() ? 40 : hView() * 0.3)));
    }),
  );

  // ---------------------------------------------------------------- looking ahead with the pointer

  const stopSkim = (): void => {
    if (skim() === null) return;
    setSkim(null);
    api().previewAt(null);
  };
  const skimTo = (x: number): void => {
    const free =
      ui.previewAxis &&
      !playing() &&
      project.open &&
      live.id === null &&
      !textSession() &&
      !ui.sourcePreviewId &&
      !ui.multicamView &&
      !ui.dialog;
    const time = Math.max(0, tl.timeAt(x));
    if (!free || time >= duration()) return stopSkim();
    if (time === skim()) return;
    setSkim(time);
    api().previewAt(time);
  };
  // Anything that moves the playhead or starts an edit wins over looking.
  createEffect(on([playhead, playing, () => live.id, () => ui.previewAxis], stopSkim, { defer: true }));

  // ---------------------------------------------------------------- pointer

  let space = false;
  let menuAt = 0;

  const clearHover = (): void => {
    if (!gestureRunning() && fx.razor) tl.fx = {};
    if (hoverVolume) {
      hoverVolume = null;
      redraw();
    }
  };
  const hover = (e: PointerEvent): void => {
    if (gestureRunning()) return;
    const p = pointOf(tl, e);
    if (p.x < HEADER_W) {
      wrap.style.cursor = '';
      wrap.title = '';
      clearHover();
      return stopSkim();
    }
    const at = pick(tl, p);
    wrap.style.cursor = space ? 'grab' : at.cursor;
    if (wrap.title !== (at.tip ?? '')) wrap.title = at.tip ?? '';
    if (hoverVolume !== (at.volume ?? null)) {
      hoverVolume = at.volume ?? null;
      redraw();
    }
    if (at.razor) {
      const { row } = at.razor;
      const y: [number, number] = row ? [row.y, row.y + row.h] : [RULER_H, size().h];
      tl.fx = { razor: { x: tl.xOf(at.razor.t), y0: y[0], y1: y[1] } };
    } else if (fx.razor) tl.fx = {};
    if (p.y > RULER_H) skimTo(p.x);
    else stopSkim();
  };
  const onDown = (e: PointerEvent): void => {
    if (e.button === 2) return;
    wrap.focus({ preventScroll: true });
    setUi('focus', 'timeline');
    const p = pointOf(tl, e);
    if (p.x < HEADER_W) return;
    stopSkim();
    clearHover();
    if (e.button === 1 || space) {
      e.preventDefault();
      if (space) A.togglePlay(); // the key already started playback
      runGesture(tl, e, panGesture(tl, p));
      return;
    }
    if (e.button !== 0) return;
    const g = pick(tl, p).press?.();
    if (g) runGesture(tl, e, g);
  };
  const onWheel = (e: WheelEvent): void => {
    e.preventDefault();
    const p = pointOf(tl, e);
    const d = wheelDelta(e, { w: hView(), h: size().h });
    if (p.x < HEADER_W && e.altKey) {
      const row = rows().find((r) => p.y >= r.y && p.y < r.y + rowH(r));
      const height = row && Math.max(24, Math.min(160, row.h - Math.sign(d.y || d.x) * 8));
      if (row && height !== undefined && height !== row.h)
        void A.run({ type: 'setTrackFlags', id: row.id, flags: { height } }, true);
    } else if (e.ctrlKey || e.metaKey) {
      A.zoom(Math.exp(-Math.max(-240, Math.min(240, d.y)) * 0.0015), Math.max(0, p.x - HEADER_W));
    } else if (e.shiftKey || e.altKey || Math.abs(d.x) > Math.abs(d.y)) scrollX(ui.scrollX + (d.x || d.y));
    else scrollY(ui.scrollY + d.y);
  };
  const onContext = (e: MouseEvent): void => {
    e.preventDefault();
    if (gestureRunning()) return;
    const p = pointOf(tl, e);
    if (p.x < HEADER_W) return;
    setUi('focus', 'timeline');
    stopSkim();
    const at = pick(tl, { ...p, ctrl: false, shift: false, alt: false });
    const c = at.clip ? project.clips[at.clip] : undefined;
    let items: MenuItem[];
    if (at.marker) items = markerMenu(at.marker);
    else if (at.keys?.length) {
      const refs = at.keys;
      if (!refs.every((r) => ui.selectedKeys.some((k) => k.id === r.id))) setUi('selectedKeys', refs);
      items = keyMenu([...ui.selectedKeys]);
    } else if (c) {
      if (!ui.selection.includes(c.id)) select([c.id]);
      items = clipMenu(c);
    } else items = emptyMenu(at.track, Math.max(0, tl.timeAt(p.x)));
    menuAt = performance.now();
    setMenu({ x: e.clientX, y: e.clientY, items });
  };

  onMount(() => {
    onVisuals(redraw);
    installBenchHook(() => {
      dirty.bg = dirty.content = true;
      cancelAnimationFrame(raf);
      paint();
      return lastBreakdown.bg + lastBreakdown.content + lastBreakdown.overlay;
    });
    const ro = new ResizeObserver(() => {
      const r = wrap.getBoundingClientRect();
      setSize({ w: r.width, h: r.height });
    });
    ro.observe(wrap);
    const leaveZone = registerZone(timelineZone(tl));
    const key = (e: KeyboardEvent): void => {
      if (e.code !== 'Space') return;
      const el = document.activeElement;
      space = e.type === 'keydown' && (el === wrap || el === document.body);
    };
    const blur = (): void => {
      space = false;
      stopSkim();
      clearHover();
    };
    window.addEventListener('keydown', key, true);
    window.addEventListener('keyup', key, true);
    window.addEventListener('blur', blur);
    // Not passive: the page must not scroll or zoom along.
    wrap.addEventListener('wheel', onWheel, { passive: false });
    onCleanup(() => {
      abortGesture();
      stopSkim();
      leaveZone();
      onVisuals(() => undefined);
      ro.disconnect();
      cancelAnimationFrame(raf);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('keyup', key, true);
      window.removeEventListener('blur', blur);
      wrap.removeEventListener('wheel', onWheel);
    });
  });

  const empty = createMemo(() => project.open && !Object.keys(project.clips).length);
  const mainRow = (): LayoutTrack | undefined => rows().find((r) => r.isMain);

  return (
    <div class="timeline">
      <Toolbar onMenu={setMenu} />
      <Show when={project.scope.length}>
        <nav class="tl-scope" aria-label={t('Opened compound clip')}>
          <button
            class="icon-btn"
            aria-label={t('Back')}
            title={t('Back')}
            onClick={() => void runCommand('timeline.up')}
          >
            <Icon name="ArrowLeft" size={14} class="flip" />
          </button>
          <button onClick={() => void openScope([])}>{t('Main timeline')}</button>
          <For each={project.scope}>
            {(s, i) => (
              <>
                <Icon name="ChevronRight" size={12} class="flip" />
                <button
                  aria-current={i() === project.scope.length - 1 ? 'page' : undefined}
                  onClick={() => void openScope(project.scope.slice(0, i() + 1).map((x) => x.id))}
                >
                  {s.name}
                </button>
              </>
            )}
          </For>
        </nav>
      </Show>
      <div class="sr-only" aria-live="polite">
        {spoken()}
      </div>
      <div
        class="tl-body"
        ref={wrap}
        tabIndex={0}
        role="application"
        aria-label={t('Timeline. Ctrl and the arrow keys go from clip to clip.')}
        onPointerDown={onDown}
        onPointerMove={hover}
        onPointerLeave={() => {
          clearHover();
          stopSkim();
        }}
        onDblClick={(e) => {
          const p = pointOf(tl, e);
          if (p.x >= HEADER_W && performance.now() - menuAt > 400) pick(tl, p).open?.();
        }}
        onContextMenu={onContext}
      >
        <canvas ref={bg} />
        <canvas ref={content} />
        <Show when={empty() && !livePreview()}>
          <div
            class="tl-empty"
            style={{ top: `${mainRow()?.y ?? 0}px`, height: `${mainRow()?.h ?? 0}px`, left: `${HEADER_W + 10}px` }}
          >
            <Icon name="Film" size={16} />
            {t('Drag material here and start to create')}
          </div>
        </Show>
        <canvas ref={overlay} />
        <Headers tl={tl} onMenu={setMenu} />
        <ScrollBar
          dir="h"
          aria-label={t('Scroll timeline horizontally')}
          length={hView()}
          view={hView()}
          content={hContent()}
          value={ui.scrollX}
          onScroll={scrollX}
          style={{ left: `${HEADER_W}px`, bottom: '0' }}
        />
        <Show when={vScrollable()}>
          <ScrollBar
            dir="v"
            aria-label={t('Scroll tracks vertically')}
            length={Math.max(1, areaH() - RULER_H)}
            view={areaH() - RULER_H}
            content={layout().contentH + 20}
            value={ui.scrollY}
            onScroll={scrollY}
            style={{ right: '0', top: `${RULER_H}px` }}
          />
        </Show>
        <Show when={ui.debugOverlay}>
          <div class="tl-debug mono">
            {t('timeline frame {frameMs} ms · {n} clips', {
              frameMs: frameMs().toFixed(2),
              n: Object.keys(project.clips).length,
            })}
          </div>
        </Show>
      </div>
      <Show when={menu()} keyed>
        {(m) => <Menu x={m.x} y={m.y} items={m.items} onClose={() => setMenu(null)} />}
      </Show>
      <MarkerDialogs />
    </div>
  );
}
