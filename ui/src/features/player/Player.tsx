// The preview: frames from the engine, and everything done on the canvas.
import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { PreviewFrame } from '../../core/ipc/backend';
import type { Color, Vec2 } from '../../core/ipc/model';
import { fps, project } from '../../core/store/project';
import { select, setUi, ui } from '../../core/store/ui';
import { pixelRatio } from '../../core/scale';
import { clockNow, monitorTime, playhead, playing, skim, switchMonitor } from '../../core/store/playback';
import { frameShown } from '../../core/shownFrame';
import { I420Presenter, FrameRing } from './presenter';
import { multicamAt, switchAngle, toggleMulticamView, togglePlay } from '../../core/actions';
import { formatTimecode, fpsValue } from '../../core/time';
import { animStep, setProp } from '../../core/props';
import { burstLive, endBurst, mergeSteps } from '../../core/live';
import { dragPointer } from '../../core/pointer';
import { toPosition } from '../../core/arrange';
import { boundsOf, canvasH, canvasW, fitSize, hitLayers, sceneAt, type SceneLayer } from '../../core/scene';
import { closeText, isTextClip, openText, textSession } from '../../core/textSession';
import { colorRequest } from '../../core/color';
import { capitalize } from '../../core/util';
import { editLatency, noteDraw } from '../../core/latency';
import { t } from '../../core/i18n';
import { canvasMenu } from './canvasMenu';
import { registerZone } from '../../core/dnd';
import { playerZone } from './drop';
import { Gizmo } from './Gizmo';
import { startMove } from './gestures';
import { MaskOverlay } from './MaskOverlay';
import { MotionPath } from './MotionPath';
import { offsetAt, overEditedText, startSelect, TextEditor } from './TextEditor';
import { activeRatioLabel, TransportBar } from './TransportBar';
import { CropOverlay } from './CropOverlay';
import { CompareLine } from './CompareLine';
import { CornerPins } from './CornerPins';
import { cropping } from '../../core/crop';
import { sourceAsset, sourceStart } from '../../core/source';
import { pen, setPen } from '../../core/masks';
import { selectedLayers, toCanvas, toStage, zoomOf, type StageCtx, type View } from './stage';
import './player.css';

export function Player(): JSX.Element {
  let root!: HTMLDivElement;
  let host!: HTMLDivElement;
  let glCanvas!: HTMLCanvasElement;
  let canvas2d!: HTMLCanvasElement;
  const ring = new FrameRing(8);
  let presenter: I420Presenter | null = null;
  let lastFrame: PreviewFrame | null = null;
  const [view, setView] = createSignal<View>({ w: 640, h: 360, rx: 0, ry: 0, rw: 640, rh: 360 });
  const [frameKind, setFrameKind] = createSignal<'i420' | 'canvas'>('i420');
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [stats, setStats] = createSignal({ fps: 0, upload: 0, render: 0, dropped: 0, underruns: 0, edit: 0 });
  const [zoom, setZoom] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 0, y: 0 });
  const [spaceDown, setSpaceDown] = createSignal(false);
  const [hasFrame, setHasFrame] = createSignal(false);
  const [hover, setHover] = createSignal<SceneLayer | null>(null);
  const [cursor, setCursor] = createSignal('');
  const [marquee, setMarquee] = createSignal<{ x: number; y: number; w: number; h: number } | null>(null);
  const ctx: StageCtx = { host: () => host, view: () => view() };

  const drawCurrent = (v: { w: number; h: number; rx: number; ry: number; rw: number; rh: number }): void => {
    const dpr = pixelRatio();
    if (frameKind() === 'i420') {
      presenter?.draw(glCanvas.width, glCanvas.height, v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
    } else if (lastFrame?.kind === 'canvas') {
      const ctx = canvas2d.getContext('2d');
      if (ctx) {
        ctx.fillStyle = '#111114';
        ctx.fillRect(0, 0, canvas2d.width, canvas2d.height);
        ctx.fillStyle = '#000';
        ctx.fillRect(v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
        ctx.drawImage(lastFrame.canvas, v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
      }
    }
  };

  const layout = (): void => {
    const r = host.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return;
    const dpr = pixelRatio();
    const pad = 24;
    const [fitW, fitH] = fitSize(canvasW(), canvasH(), Math.max(16, r.width - pad), Math.max(16, r.height - pad));
    const rw = fitW * zoom();
    const rh = fitH * zoom();
    const rx = (r.width - rw) / 2 + pan().x;
    const ry = (r.height - rh) / 2 + pan().y;
    const nextView = { w: r.width, h: r.height, rx, ry, rw, rh };
    setView(nextView);
    const pw = Math.max(1, Math.round(r.width * dpr));
    const ph = Math.max(1, Math.round(r.height * dpr));
    for (const c of [glCanvas, canvas2d]) {
      if (c.width !== pw || c.height !== ph) {
        c.width = pw;
        c.height = ph;
        c.style.width = `${r.width}px`;
        c.style.height = `${r.height}px`;
      }
    }
    drawCurrent(nextView);
    configure();
  };
  const resetView = (): void => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
    layout();
  };
  /** Zooms and keeps the canvas point at `(mx, my)` (from the stage centre) in place. */
  const zoomTo = (next: number, mx = 0, my = 0): void => {
    const z = Math.max(0.1, Math.min(16, next));
    const r = z / zoom();
    const p = pan();
    setPan({ x: mx - (mx - p.x) * r, y: my - (my - p.y) * r });
    setZoom(z);
  };
  /** Size of the window on the second screen: pictures must be sharp there, too. */
  let second: [number, number] | null = null;
  onCleanup(
    api().playerWindow.onSize((s) => {
      second = s;
      configure();
    }),
  );
  const configure = (() => {
    let id = 0;
    return () => {
      window.clearTimeout(id);
      id = window.setTimeout(() => {
        const dpr = pixelRatio();
        const v = view();
        // Cap preview render width cleanly to avoid oversized software/GPU readbacks.
        const maxW = Math.min(canvasW(), 1920);
        const [secondW] = second ? fitSize(canvasW(), canvasH(), second[0], second[1]) : [0];
        const w = Math.min(Math.round(Math.max(v.rw * dpr, secondW)), maxW);
        const h = Math.round((w * canvasH()) / Math.max(1, canvasW()));
        api().previewConfigure(Math.max(16, w), Math.max(16, h), ui.quality);
      }, 80);
    };
  })();

  let frames = 0;
  let lastFpsT = performance.now();
  let raf = 0;
  let lastSeq = -1;
  const presentOnce = (): void => {
    const f = ring.pick(clockNow(), playing());
    if (!f || f.seq === lastSeq) return;
    lastSeq = f.seq;
    lastFrame = f;
    frameShown(f);
    if (!hasFrame()) setHasFrame(true);
    const v = view();
    const dpr = pixelRatio();
    if (f.kind === 'i420') {
      if (frameKind() !== 'i420') setFrameKind('i420');
      presenter?.upload(f);
      presenter?.draw(glCanvas.width, glCanvas.height, v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
    } else {
      if (frameKind() !== 'canvas') setFrameKind('canvas');
      const ctx = canvas2d.getContext('2d');
      if (ctx) {
        ctx.fillStyle = '#111114';
        ctx.fillRect(0, 0, canvas2d.width, canvas2d.height);
        ctx.fillStyle = '#000';
        ctx.fillRect(v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
        ctx.drawImage(f.canvas, v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
      }
    }
    frames++;
    const now = performance.now();
    noteDraw({
      seq: f.seq,
      live: f.kind === 'i420' ? (f.live ?? 0) : 0,
      width: f.kind === 'i420' ? f.width : f.canvas.width,
      renderMs: f.kind === 'i420' ? f.renderUs / 1000 : 0,
      uploadMs: presenter?.uploadMs ?? 0,
      at: now,
    });
    if (now - lastFpsT > 500) {
      const fpsNow = (frames * 1000) / (now - lastFpsT);
      // Only while the overlay is shown: this runs for every frame.
      if (ui.debugOverlay) {
        const render = f.kind === 'i420' ? f.renderUs / 1000 : 0;
        setStats((s) => ({
          ...s,
          fps: fpsNow,
          upload: presenter?.uploadMs ?? 0,
          render,
          edit: editLatency()?.p95 ?? 0,
        }));
      }
      frames = 0;
      lastFpsT = now;
    }
  };
  const present = (): void => {
    raf = requestAnimationFrame(present);
    presentOnce();
  };

  onMount(() => {
    presenter = I420Presenter.create(glCanvas);
    const ro = new ResizeObserver(layout);
    ro.observe(host);
    // eslint-disable-next-line solid/reactivity -- imperative frame callback
    const unsub = api().frames.subscribe((f) => {
      const flushed = ring.push(f);
      // Present immediately when paused/editing or when a live playback edit
      // flushed stale lookahead frames, instead of waiting up to 16ms for rAF.
      if (!playing() || flushed) presentOnce();
    });
    raf = requestAnimationFrame(present);
    onCleanup(registerZone(playerZone(ctx)));
    const fitEv = (): void => resetView();
    window.addEventListener('flickline:player-fit', fitEv);
    const statsTimer = window.setInterval(() => {
      if (!ui.debugOverlay) return;
      void api()
        .playbackStats()
        .then((st) => {
          if (st) setStats((s) => ({ ...s, dropped: st.dropped, underruns: st.audioUnderruns }));
        });
    }, 500);
    onCleanup(() => {
      ro.disconnect();
      unsub();
      cancelAnimationFrame(raf);
      window.clearInterval(statsTimer);
      window.removeEventListener('flickline:player-fit', fitEv);
    });
  });

  // Reset ring and refresh initial frame when switching projects.
  createEffect(
    on(
      () => project.id,
      () => {
        ring.clear();
        lastSeq = -1;
        lastFrame = null;
        setHasFrame(false);
        if (project.open) api().seek(playhead(), false);
      },
    ),
  );

  createEffect(on([canvasW, canvasH, () => ui.quality, zoom, pan], () => layout(), { defer: true }));
  createEffect(
    on(
      () => ui.sourcePreviewId,
      (id) => {
        ring.clear();
        lastSeq = -1;
        const start = id ? sourceStart() : playhead();
        void switchMonitor(start, api().sourcePreview(id)).then(() => {
          // The playhead may have been moved in the meantime.
          if (ui.sourcePreviewId !== id || !project.open) return;
          if (!id) api().seek(playhead(), false);
          else if (start) api().seek(start, false);
        });
      },
      { defer: true },
    ),
  );

  // Angle viewer: group shown at the playhead (cells mirror cl_model::multicam::cell).
  const angleView = createMemo(() => (ui.multicamView ? multicamAt(playhead()) : undefined));
  const angleCell = (i: number, n: number): [number, number, number, number] => {
    const cols = Math.max(1, Math.ceil(Math.sqrt(n)));
    const rows = Math.max(1, Math.ceil(n / cols));
    const size = 1 / cols;
    const top = (1 - rows * size) / 2;
    return [(i % cols) * size, top + Math.floor(i / cols) * size, size, size];
  };

  /** The colour shown at a point, display values 0..1. */
  const readPixel = (e: PointerEvent): Color | null => {
    const r = host.getBoundingClientRect();
    const dpr = pixelRatio();
    const px = Math.round((e.clientX - r.left) * dpr);
    const py = Math.round((e.clientY - r.top) * dpr);
    const inside = (v: number, n: number): number => Math.max(0, Math.min(n - 1, v));
    let d: ArrayLike<number> | undefined;
    if (frameKind() === 'canvas') {
      d = canvas2d.getContext('2d')?.getImageData(inside(px, canvas2d.width), inside(py, canvas2d.height), 1, 1).data;
    } else {
      // The buffer is gone after it was shown: draw it again, then read.
      drawCurrent(view());
      const gl = glCanvas.getContext('webgl2');
      const buf = new Uint8Array(4);
      gl?.readPixels(
        inside(px, glCanvas.width),
        inside(glCanvas.height - 1 - py, glCanvas.height),
        1,
        1,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        buf,
      );
      if (gl) d = buf;
    }
    return d ? { r: (d[0] ?? 0) / 255, g: (d[1] ?? 0) / 255, b: (d[2] ?? 0) / 255, a: 1 } : null;
  };
  const picking = (): boolean => ui.eyedropperActive || !!colorRequest();
  const samplePixel = (e: PointerEvent): boolean => {
    if (!picking()) return false;
    e.preventDefault();
    const c = readPixel(e);
    const answer = colorRequest();
    if (answer) {
      const at = toCanvas(ctx, e);
      answer(c && { color: c, at: { x: at.x / canvasW(), y: at.y / canvasH() } });
      return true;
    }
    setUi('eyedropperActive', false);
    const clip = project.clips[ui.selection[0] ?? ''];
    if (clip?.kind.type !== 'media' || !clip.kind.chromaKey) return true;
    // The clip's own colour: what is shown is already keyed and graded.
    const p = toCanvas(ctx, e);
    void api()
      .sampleSourceColor(clip.id, playhead(), p.x / canvasW(), p.y / canvasH())
      .catch(() => null)
      .then((s) => {
        const color = s ? { r: s[0], g: s[1], b: s[2], a: 1 } : c;
        if (color) void setProp(clip, 'kind.chromaKey.color', color);
      });
    return true;
  };

  const onStageWheel = (e: WheelEvent): void => {
    const r = host.getBoundingClientRect();
    if (e.ctrlKey) {
      e.preventDefault();
      zoomTo(zoom() * Math.exp(-e.deltaY * 0.002), e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2);
    } else if (zoom() > 1) {
      e.preventDefault();
      const [dx, dy] = e.shiftKey && !e.deltaX ? [e.deltaY, 0] : [e.deltaX, e.deltaY];
      const [lx, ly] = [view().rw / 2, view().rh / 2];
      const p = pan();
      setPan({ x: Math.max(-lx, Math.min(lx, p.x - dx)), y: Math.max(-ly, Math.min(ly, p.y - dy)) });
    }
  };

  // ------------------------------------------------------------ pointer

  const busy = (): boolean => ui.multicamView || !!ui.sourcePreviewId || !!cropping() || !!pen();
  /** Grabbing distance around tiny pictures, canvas pixels. */
  const reach = (): number => 12 / Math.max(1e-6, zoomOf(view()));
  const under = (p: Vec2): SceneLayer[] => (busy() ? [] : hitLayers(sceneAt(playhead()), p, reach()));

  const onStageMove = (e: PointerEvent): void => {
    if (e.buttons || busy() || picking()) {
      setHover(null);
      return;
    }
    const p = toCanvas(ctx, e);
    if (textSession()?.canvas() && overEditedText(ctx, p)) {
      setHover(null);
      setCursor('text');
      return;
    }
    const hits = under(p);
    const mine = hits.find((l) => ui.selection.includes(l.clip.id));
    setHover(mine ? null : (hits[0] ?? null));
    setCursor(hits.length ? 'move' : '');
  };

  let last = { x: 0, y: 0, t: 0, n: 0 };
  const startPan = (e: PointerEvent): void => {
    e.preventDefault();
    const [x0, y0, p0] = [e.clientX, e.clientY, pan()];
    dragPointer(host, e, {
      move: (ev) => {
        panned = true;
        setPan({ x: p0.x + ev.clientX - x0, y: p0.y + ev.clientY - y0 });
      },
      up: () => undefined,
      cancel: () => setPan(p0),
    });
  };
  const startMarquee = (e: PointerEvent, add: boolean): void => {
    const from = toCanvas(ctx, e);
    const [x0, y0] = [e.clientX, e.clientY];
    const before = add ? [...ui.selection] : [];
    const scene = busy() ? [] : sceneAt(playhead()).filter((l) => !l.locked);
    let moved = false;
    const end = (): void => {
      setMarquee(null);
      if (!moved && !add) select([]);
    };
    dragPointer(host, e, {
      move: (ev) => {
        if (!moved && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 3) return;
        moved = true;
        const p = toCanvas(ctx, ev);
        const b = {
          x0: Math.min(from.x, p.x),
          x1: Math.max(from.x, p.x),
          y0: Math.min(from.y, p.y),
          y1: Math.max(from.y, p.y),
        };
        setMarquee({ x: b.x0, y: b.y0, w: b.x1 - b.x0, h: b.y1 - b.y0 });
        const hit = scene
          .filter((l) => {
            const q = boundsOf([l]);
            return q.x0 < b.x1 && q.x1 > b.x0 && q.y0 < b.y1 && q.y1 > b.y0;
          })
          .map((l) => l.clip.id);
        const next = [...new Set([...before, ...hit])];
        if (next.join() !== ui.selection.join()) select(next);
      },
      up: end,
      cancel: end,
    });
  };

  const onStagePointerDown = (e: PointerEvent): void => {
    if (samplePixel(e)) return;
    setHover(null);
    if (spaceDown() || e.button === 1) return startPan(e);
    if (cropping()) return;
    const near = Math.hypot(e.clientX - last.x, e.clientY - last.y) < 4;
    const now = performance.now();
    const clicks = near && now - last.t < 400 && e.button === 0 ? last.n + 1 : 1;
    const again = near && now - last.t > 350;
    last = { x: e.clientX, y: e.clientY, t: now, n: clicks };
    if (e.button !== 0) return;

    const p = toCanvas(ctx, e);
    const editing = textSession();
    if (editing?.canvas()) {
      const own = selectedLayers()[0];
      if (own && overEditedText(ctx, p)) {
        // The rim around the text moves it, the inside belongs to the caret.
        const rim = !hitLayers([own], p, 0).length;
        if (rim || e.altKey) startMove(e, ctx, [own], false);
        else startSelect(e, ctx, clicks);
        return;
      }
      closeText();
    }
    root.focus({ preventScroll: true });
    const add = e.shiftKey || e.ctrlKey;
    const hits = under(p);
    const mine = hits.find((l) => ui.selection.includes(l.clip.id));
    const target = mine ?? hits[0];
    if (!target) return startMarquee(e, add);
    if (clicks === 2 && !add && isTextClip(target.clip)) {
      e.preventDefault();
      const at = offsetAt(target, p);
      openText(target.clip.id, { canvas: true, ...(at === undefined ? {} : { at }) });
      return;
    }
    if (!mine) select(add ? [...ui.selection, target.clip.id] : [target.clip.id]);
    startMove(e, ctx, selectedLayers(), e.altKey, () => {
      if (add) {
        if (mine) select(ui.selection.filter((id) => id !== target.clip.id));
      } else if (e.altKey || (mine && again && hits.length > 1)) {
        // The next picture below the one that is selected.
        const next = hits[(hits.indexOf(target) + 1) % hits.length];
        if (next) select([next.clip.id]);
      } else if (ui.selection.length > 1) select([target.clip.id]);
    });
  };

  const onContextMenu = (e: MouseEvent): void => {
    e.preventDefault();
    if (busy()) return;
    const hits = under(toCanvas(ctx, e));
    const target = hits.find((l) => ui.selection.includes(l.clip.id)) ?? hits[0];
    if (target && !ui.selection.includes(target.clip.id)) select([target.clip.id]);
    setMenu({ x: e.clientX, y: e.clientY, items: canvasMenu(target, hits) });
  };

  // ------------------------------------------------------------ keyboard

  // Arrow keys: one undo step per burst.
  const nudgeKey = {};
  let nudgeAt = 0;
  let panned = false;
  const onKeyDown = (e: KeyboardEvent): void => {
    if (e.target !== root) return;
    if (e.key === 'Escape' && pen()) {
      e.stopPropagation();
      setPen(null);
      return;
    }
    if (e.key === 'Escape' && picking()) {
      e.stopPropagation();
      setUi('eyedropperActive', false);
      colorRequest()?.(null);
      return;
    }
    if (e.code === 'Space' && !e.ctrlKey && !e.altKey && !e.shiftKey && (zoom() !== 1 || spaceDown())) {
      // Held for panning; a short press still plays (see `onKeyUp`).
      e.preventDefault();
      if (!e.repeat) {
        panned = false;
        setSpaceDown(true);
      }
      return;
    }
    if (e.ctrlKey || e.altKey || !['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    const layers = selectedLayers().filter((l) => !l.locked);
    if (!layers.length) return;
    e.preventDefault();
    e.stopPropagation();
    const step = e.shiftKey ? 10 : 1;
    const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
    const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
    const { edit, fresh } = burstLive(nudgeKey, t('Move'));
    if (fresh) nudgeAt = playhead();
    const s = mergeSteps(
      ...layers.map((l) => animStep(l.clip, 'kind.visual.position', toPosition(l.cx + dx, l.cy + dy), nudgeAt)),
    );
    edit.update(s.commands, { overrides: s.overrides ?? {} });
  };
  const onKeyUp = (e: KeyboardEvent): void => {
    if (e.code !== 'Space' || !spaceDown()) return;
    setSpaceDown(false);
    if (!panned) togglePlay();
  };
  // A nudge belongs to its clips: selecting others ends it.
  createEffect(
    on(
      () => ui.selection.join(),
      () => endBurst(nudgeKey),
      { defer: true },
    ),
  );

  const hamburger = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.right - 220,
      y: r.bottom + 4,
      items: [
        {
          label: t('Preview quality'),
          submenu: (['full', 'half', 'quarter'] as const).map((q) => ({
            label: t(capitalize(q)),
            checked: ui.quality === q,
            action: () => setUi('quality', q),
          })),
        },
        {
          label: t('Compare before and after color'),
          checked: ui.compare !== null,
          action: () => setUi('compare', ui.compare === null ? 0.5 : null),
        },
        { label: t('Safe zones'), checked: ui.safeZones, action: () => setUi('safeZones', !ui.safeZones) },
        {
          label: t('Grid (rule of thirds)'),
          checked: ui.gridOverlay,
          action: () => setUi('gridOverlay', !ui.gridOverlay),
        },
        {
          label: t('Performance overlay'),
          checked: ui.debugOverlay,
          action: () => setUi('debugOverlay', !ui.debugOverlay),
        },
      ],
    });
  };

  return (
    <div
      ref={root}
      class={`player ${ui.fullscreen ? 'fullscreen' : ''}`}
      tabIndex={0}
      onKeyDown={onKeyDown}
      onKeyUp={onKeyUp}
      onBlur={() => setSpaceDown(false)}
    >
      <div class="panel-title">
        <Show when={sourceAsset()} fallback={<>{t('Player')}</>}>
          {(asset) => (
            <span class="src-banner">
              <span class="badge-src">{t('Source')}</span>
              <span class="trunc">{asset().name}</span>
              <button
                class="chip"
                title={t('Close preview and return to timeline')}
                onClick={() => {
                  setUi('sourcePreviewId', null);
                  setUi('mediaSelection', []);
                }}
              >
                <Icon name="X" size={11} /> {t('Close')}
              </button>
            </span>
          )}
        </Show>
        <span class="dim-pill mono" title={t('Canvas dimensions and frame rate')}>
          {t('{width}×{height} · {fps}fps', {
            width: canvasW(),
            height: canvasH(),
            fps: Math.round(fpsValue(fps()) * 100) / 100,
          })}
        </span>
        <Show when={zoom() !== 1}>
          <span class="zoom-badge mono" onClick={resetView} title={t('Reset zoom (Alt+Shift+Z)')}>
            {Math.round(zoom() * 100)}%
          </span>
        </Show>
        <span style={{ 'margin-inline-start': 'auto' }} />
        <Show when={project.multicam.length > 0}>
          <button
            class={`chip angles-btn ${ui.multicamView ? 'on' : ''}`}
            title={t('Angle viewer (Alt+Shift+V): show all camera angles, press 1–9 to cut')}
            onClick={() => toggleMulticamView()}
          >
            <Icon name="LayoutGrid" size={12} /> {t('Angles')}
          </button>
        </Show>
        <button class="icon-btn" aria-label={t('Player menu')} onClick={hamburger}>
          <Icon name="Menu" />
        </button>
      </div>
      <div
        class={`stage ${picking() ? 'eyedropper' : spaceDown() ? 'panning' : ''}`}
        ref={host}
        style={{ cursor: picking() || spaceDown() ? undefined : cursor() || undefined }}
        onPointerDown={onStagePointerDown}
        onPointerMove={onStageMove}
        onPointerLeave={() => setHover(null)}
        onMouseDown={(e) => {
          // The canvas text field keeps the keyboard; the stage never scrolls.
          if (textSession()?.canvas() || e.button === 1) e.preventDefault();
        }}
        onContextMenu={onContextMenu}
        onWheel={onStageWheel}
      >
        <canvas ref={glCanvas} style={{ display: frameKind() === 'i420' ? 'block' : 'none' }} />
        <canvas ref={canvas2d} style={{ display: frameKind() === 'canvas' ? 'block' : 'none' }} />
        <div
          class="canvas-backdrop"
          style={{
            left: `${view().rx}px`,
            top: `${view().ry}px`,
            width: `${view().rw}px`,
            height: `${view().rh}px`,
            opacity: hasFrame() ? 0 : 1,
          }}
        />
        <Show when={angleView()}>
          {(av) => (
            <div
              class="angle-grid"
              style={{
                left: `${view().rx}px`,
                top: `${view().ry}px`,
                width: `${view().rw}px`,
                height: `${view().rh}px`,
              }}
            >
              <For each={av().group.angles}>
                {(ang, i) => {
                  const r = (): [number, number, number, number] => angleCell(i(), av().group.angles.length);
                  return (
                    <button
                      class={`angle-cell ${i() === av().angle ? 'active' : ''}`}
                      style={{
                        left: `${r()[0] * 100}%`,
                        top: `${r()[1] * 100}%`,
                        width: `${r()[2] * 100}%`,
                        height: `${r()[3] * 100}%`,
                      }}
                      title={t('Cut to {name} ({i})', { name: ang.name, i: i() + 1 })}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        void switchAngle(i());
                      }}
                    >
                      <span class="angle-label">
                        <b>{i() + 1}</b> {ang.name}
                      </span>
                    </button>
                  );
                }}
              </For>
            </div>
          )}
        </Show>
        <svg class="overlay" width={view().w} height={view().h}>
          <rect
            x={view().rx + 0.5}
            y={view().ry + 0.5}
            width={Math.max(0, view().rw - 1)}
            height={Math.max(0, view().rh - 1)}
            class="canvas-frame"
          />
          <Show when={ui.gridOverlay}>
            <For each={[1, 2]}>
              {(i) => (
                <>
                  <line
                    x1={view().rx + (view().rw * i) / 3}
                    y1={view().ry}
                    x2={view().rx + (view().rw * i) / 3}
                    y2={view().ry + view().rh}
                    class="grid"
                  />
                  <line
                    x1={view().rx}
                    y1={view().ry + (view().rh * i) / 3}
                    x2={view().rx + view().rw}
                    y2={view().ry + (view().rh * i) / 3}
                    class="grid"
                  />
                </>
              )}
            </For>
          </Show>
          <Show when={ui.safeZones}>
            <rect
              x={view().rx + view().rw * 0.05}
              y={view().ry + view().rh * 0.05}
              width={view().rw * 0.9}
              height={view().rh * 0.9}
              class="safe"
            />
            <rect
              x={view().rx + view().rw * 0.1}
              y={view().ry + view().rh * 0.1}
              width={view().rw * 0.8}
              height={view().rh * 0.8}
              class="safe"
            />
          </Show>
          {/* While the timeline shows another moment the handles would be in the wrong place. */}
          <Show when={skim() === null}>
            <Show when={!cropping()} fallback={<CropOverlay ctx={ctx} bar={host} />}>
              <MotionPath ctx={ctx} />
              <Show when={!pen()}>
                <Gizmo ctx={ctx} hover={hover()} />
                <CornerPins ctx={ctx} />
              </Show>
              <MaskOverlay ctx={ctx} />
            </Show>
          </Show>
          <Show when={marquee()}>
            {(m) => {
              const a = (): Vec2 => toStage(view(), m());
              return (
                <rect
                  class="marquee"
                  x={a().x}
                  y={a().y}
                  width={m().w * zoomOf(view())}
                  height={m().h * zoomOf(view())}
                />
              );
            }}
          </Show>
        </svg>
        <TextEditor ctx={ctx} />
        <CompareLine ctx={ctx} />
        <Show when={ui.debugOverlay}>
          <div class="debug mono">
            {t(
              'fps {stats} · upload {stats2} ms · render {stats3} ms · edit p95 {stats4} ms · ring {ring} · drop {dropped} · xrun {underruns}',
              {
                stats: stats().fps.toFixed(1),
                stats2: stats().upload.toFixed(2),
                stats3: stats().render.toFixed(2),
                stats4: stats().edit.toFixed(0),
                n: ring.length,
                dropped: stats().dropped,
                underruns: stats().underruns,
              },
            )}
          </div>
        </Show>
        <Show when={sourceAsset()?.kind === 'audio'}>
          <div class="audio-preview-card" onPointerDown={(e) => e.stopPropagation()}>
            <div class="audio-preview-icon">
              <Icon name="AudioLines" size={30} />
            </div>
            <div class="audio-preview-name">{sourceAsset()?.name}</div>
            <div class="audio-preview-meta mono muted">
              {formatTimecode(monitorTime(), fps())} / {formatTimecode(sourceAsset()?.info.duration ?? 0, fps())}
            </div>
            <div class="audio-preview-actions">
              <button class="btn primary sm" onClick={togglePlay}>
                <Icon name={playing() ? 'Pause' : 'Play'} size={13} /> {playing() ? t('Pause') : t('Play')}
              </button>
              <button
                class="btn sm"
                onClick={() => {
                  setUi('sourcePreviewId', null);
                  setUi('mediaSelection', []);
                }}
              >
                <Icon name="X" size={13} /> {t('Close preview')}
              </button>
            </div>
            <div class="audio-preview-hint muted">{t('Tap the item again to hide preview')}</div>
          </div>
        </Show>
        <Show when={!Object.keys(project.clips).length && !sourceAsset()}>
          <div class="empty muted">
            <span class="empty-dims mono">
              {canvasW()} × {canvasH()} ({activeRatioLabel()})
            </span>
            <span>{t('Import media and drag it to the timeline')}</span>
          </div>
        </Show>
      </div>
      <TransportBar
        source={sourceAsset()}
        zoom={zoom()}
        panned={pan().x !== 0 || pan().y !== 0}
        onZoom={(z) => zoomTo(z)}
        onFit={resetView}
      />
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
