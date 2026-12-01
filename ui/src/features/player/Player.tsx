import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { MeterLevels, PreviewFrame } from '../../core/ipc/backend';
import type { AspectPreset, Clip, FrameEval, TextStyle, VisualLayer } from '../../core/ipc/model';
import { duration, fps, project } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';
import { clockNow, playhead, playing } from '../../core/store/playback';
import { I420Presenter, FrameRing } from './presenter';
import {
  addMedia,
  beginTxn,
  commitTxn,
  multicamAt,
  pause,
  run,
  seek,
  stepFrames,
  switchAngle,
  toggleMulticamView,
  togglePlay,
} from '../../core/actions';
import { formatTimecode, fpsValue, parseTimecode } from '../../core/time';
import { evalF, evalV, localTime, setAnim, setProp, type AnimF, type AnimV } from '../../core/props';
import { capitalize, rafThrottle } from '../../core/util';
import { t } from '../../core/i18n';
import './player.css';

function srgbToLinear(c: number): number {
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

interface Box {
  cx: number;
  cy: number;
  w: number;
  h: number;
  rot: number;
}

const RATIOS: { id: AspectPreset; label: string }[] = [
  { id: 'original', label: 'Original' },
  { id: '16:9', label: '16:9' },
  { id: '9:16', label: '9:16' },
  { id: '1:1', label: '1:1' },
  { id: '4:3', label: '4:3' },
  { id: '3:4', label: '3:4' },
  { id: '21:9', label: '21:9' },
  { id: '2.35:1', label: '2.35:1' },
  { id: '2:1', label: '2:1' },
  { id: '1.85:1', label: '1.85:1' },
];

const RATIO_VALUE: Record<string, number> = {
  '16:9': 16 / 9,
  '9:16': 9 / 16,
  '1:1': 1,
  '4:3': 4 / 3,
  '3:4': 3 / 4,
  '21:9': 21 / 9,
  '2.35:1': 2.35,
  '2:1': 2,
  '1.85:1': 1.85,
};

function fit(sw: number, sh: number, dw: number, dh: number): [number, number] {
  const k = Math.min(dw / Math.max(1, sw), dh / Math.max(1, sh));
  return [sw * k, sh * k];
}

let measureCtx: CanvasRenderingContext2D | null = null;
const textMeasureCache = new Map<string, [number, number]>();

function applyTextCase(content: string, tc: TextStyle['case']): string {
  if (tc === 'upper') return content.toUpperCase();
  if (tc === 'lower') return content.toLowerCase();
  if (tc === 'title') return content.replace(/\b\w/g, (ch) => ch.toUpperCase());
  return content;
}

function cssFontFamily(name: string): string {
  if (!name || name === 'Sans') return 'sans-serif';
  if (name === 'Serif') return 'serif';
  if (name === 'Monospace') return 'monospace';
  return `"${name.replace(/"/g, '\\"')}", sans-serif`;
}

function textBaseFallback(content: string, st: TextStyle, canvasW: number, canvasH: number): [number, number] {
  measureCtx ??= document.createElement('canvas').getContext('2d');
  const ref = Math.min(canvasW, canvasH) / 1080;
  const px = Math.max(1, st.fontSize) * ref;
  const cased = applyTextCase(content || ' ', st.case);
  const lines = cased.split('\n');
  let textW = px * 0.3;
  if (measureCtx) {
    measureCtx.font = `${st.italic ? 'italic ' : ''}${st.bold ? '700 ' : '400 '}${px}px ${cssFontFamily(st.fontFamily)}`;
    for (const line of lines) {
      const extra = st.letterSpacing ? (st.letterSpacing / 100) * px * Math.max(0, line.length - 1) : 0;
      textW = Math.max(textW, measureCtx.measureText(line).width + extra);
    }
  } else {
    textW = Math.max(...lines.map((s) => s.length * px * 0.6));
  }
  const textH = lines.length * px * Math.max(0.5, st.lineSpacing);
  const strokeW = st.stroke.enabled ? st.stroke.width * ref : 0;
  const shadowExt = st.shadow.enabled ? (st.shadow.distance + st.shadow.blur * 2) * ref : 0;
  const glowExt = st.glow.enabled ? st.glow.radius * ref * 1.5 : 0;
  const bgPx = st.background.enabled ? st.background.paddingX * ref : 0;
  const bgPy = st.background.enabled ? st.background.paddingY * ref : 0;
  const margin = Math.max(strokeW + Math.max(shadowExt, glowExt) + 4 * ref, Math.max(bgPx, bgPy) + 2 * ref);
  return [textW + 2 * margin, textH + 2 * margin];
}

function textMeasureKey(content: string, st: TextStyle, canvasW: number, canvasH: number): string {
  return `${canvasW}x${canvasH}|${content}|${st.fontFamily}|${st.fontSize}|${st.bold ? 1 : 0}|${st.italic ? 1 : 0}|${st.case}|${st.letterSpacing}|${st.lineSpacing}|${st.align}|${st.stroke.enabled ? st.stroke.width : 0}|${st.shadow.enabled ? `${st.shadow.distance}:${st.shadow.blur}` : 0}|${st.glow.enabled ? st.glow.radius : 0}|${st.background.enabled ? `${st.background.paddingX}:${st.background.paddingY}` : 0}`;
}

export function Player(): JSX.Element {
  let host!: HTMLDivElement;
  let glCanvas!: HTMLCanvasElement;
  let canvas2d!: HTMLCanvasElement;
  const ring = new FrameRing(8);
  let presenter: I420Presenter | null = null;
  let lastFrame: PreviewFrame | null = null;
  const [view, setView] = createSignal({ w: 640, h: 360, rx: 0, ry: 0, rw: 640, rh: 360 });
  const [frameKind, setFrameKind] = createSignal<'i420' | 'canvas'>('i420');
  const [evaluated, setEvaluated] = createSignal<{ ver: number; t: number; frame: FrameEval } | null>(null);
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [drag, setDrag] = createSignal<Box | null>(null);
  const [guides, setGuides] = createSignal<{ v: boolean; h: boolean }>({ v: false, h: false });
  const [stats, setStats] = createSignal({ fps: 0, upload: 0, render: 0, dropped: 0, underruns: 0 });
  const [meters, setMeters] = createSignal<MeterLevels>({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
  const [tcEdit, setTcEdit] = createSignal(false);
  const [zoom, setZoom] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 0, y: 0 });
  const [spaceDown, setSpaceDown] = createSignal(false);
  const [textEdit, setTextEdit] = createSignal<{ clipId: string; text: string; style: JSX.CSSProperties } | null>(null);
  const [measureTick, setMeasureTick] = createSignal(0);
  const [hasFrame, setHasFrame] = createSignal(false);
  const canvasW = (): number => project.settings?.canvas.width ?? 1920;
  const canvasH = (): number => project.settings?.canvas.height ?? 1080;

  const drawCurrent = (v: { w: number; h: number; rx: number; ry: number; rw: number; rh: number }): void => {
    const dpr = window.devicePixelRatio || 1;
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
    const dpr = window.devicePixelRatio || 1;
    const pad = 24;
    const [fitW, fitH] = fit(canvasW(), canvasH(), Math.max(16, r.width - pad), Math.max(16, r.height - pad));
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
  const configure = (() => {
    let id = 0;
    return () => {
      window.clearTimeout(id);
      id = window.setTimeout(() => {
        const dpr = window.devicePixelRatio || 1;
        const v = view();
        // Cap preview render width cleanly to avoid oversized software/GPU readbacks.
        const maxW = Math.min(canvasW(), 1920);
        const w = Math.min(Math.round(v.rw * dpr), maxW);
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
    if (!hasFrame()) setHasFrame(true);
    const v = view();
    const dpr = window.devicePixelRatio || 1;
    if (f.kind === 'i420') {
      if (frameKind() !== 'i420') setFrameKind('i420');
      presenter?.upload(f);
      presenter?.draw(glCanvas.width, glCanvas.height, v.rx * dpr, v.ry * dpr, v.rw * dpr, v.rh * dpr);
      setStats((s) => ({ ...s, upload: presenter?.uploadMs ?? 0, render: f.renderUs / 1000 }));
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
    if (now - lastFpsT > 500) {
      setStats((s) => ({ ...s, fps: (frames * 1000) / (now - lastFpsT) }));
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
    const unMeters = api().onMeters(setMeters);
    raf = requestAnimationFrame(present);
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
      unMeters();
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
        void api().sourcePreview(id);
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

  const selected = createMemo((): Clip | undefined => {
    if (ui.multicamView) return undefined;
    const id = ui.selection[0];
    const c = id ? project.clips[id] : undefined;
    return c && ['media', 'text', 'sticker', 'caption', 'compound'].includes(c.kind.type) ? c : undefined;
  });

  // Memoize the text measurement key so transform/slider drags never trigger IPC.
  const selectedTextKey = createMemo((): string | null => {
    const c = selected();
    if (!c || (c.kind.type !== 'text' && c.kind.type !== 'caption')) return null;
    const content = c.kind.type === 'text' ? c.kind.content : c.kind.text;
    return textMeasureKey(content, c.kind.style, canvasW(), canvasH());
  });

  // Fetch exact Rust cosmic-text measurements only when text content or style changes.
  createEffect(
    on(selectedTextKey, (key) => {
      if (!key || textMeasureCache.has(key)) return;
      const c = selected();
      if (!c || (c.kind.type !== 'text' && c.kind.type !== 'caption')) return;
      const content = c.kind.type === 'text' ? c.kind.content : c.kind.text;
      void api()
        .measureText(content, c.kind.style, canvasW(), canvasH())
        .then((res) => {
          if (!res) return;
          if (textMeasureCache.size > 512) textMeasureCache.clear();
          textMeasureCache.set(key, res);
          setMeasureTick((n) => n + 1);
        })
        .catch(() => undefined);
    }),
  );

  const box = (): Box | null => {
    // Depend on measureTick so exact Rust text metrics update the gizmo immediately.
    measureTick();
    const d = drag();
    if (d) return d;
    const c = selected();
    if (!c) return null;
    const ph = playhead();
    if (ph < c.start || ph >= c.start + c.duration) return null;
    const vis = visual(c);
    if (!vis) return null;
    const v = view();
    const cw = canvasW();
    const ch = canvasH();
    const k = v.rw / Math.max(1, cw);
    const lt = localTime(c);
    const pos = evalV(vis.position, lt);
    const scale = evalV(vis.scale, lt);
    const rot = evalF(vis.rotation, lt);
    let bw: number;
    let bh: number;
    if (c.kind.type === 'media') {
      const m = project.media[c.kind.media];
      const rot90 = (c.kind.visual.rotate90 + Math.round((m?.info.rotation ?? 0) / 90)) % 2 === 1;
      const sw = (m?.info.width || 16) * c.kind.visual.crop.rect.w;
      const sh = (m?.info.height || 9) * c.kind.visual.crop.rect.h;
      [bw, bh] = fit(rot90 ? sh : sw, rot90 ? sw : sh, cw, ch);
    } else if (c.kind.type === 'sticker') {
      bw = bh = Math.min(cw, ch) * 0.4;
    } else if (c.kind.type === 'text' || c.kind.type === 'caption') {
      const content = c.kind.type === 'text' ? c.kind.content : c.kind.text;
      const st = c.kind.style;
      const key = textMeasureKey(content, st, cw, ch);
      const exact = textMeasureCache.get(key);
      [bw, bh] = exact ?? textBaseFallback(content, st, cw, ch);
    } else {
      [bw, bh] = [cw, ch];
    }
    return {
      cx: v.rx + v.rw * 0.5 * (1 + pos.x),
      cy: v.ry + v.rh * 0.5 * (1 + pos.y),
      w: Math.max(12, bw * Math.abs(scale.x) * k),
      h: Math.max(12, bh * Math.abs(scale.y) * k),
      rot,
    };
  };

  const visual = (c: Clip): { position: AnimV; scale: AnimV; rotation: AnimF } | null => {
    const k = c.kind;
    return k.type === 'media' ||
      k.type === 'text' ||
      k.type === 'sticker' ||
      k.type === 'caption' ||
      k.type === 'compound'
      ? k.visual
      : null;
  };

  const sendTransform = rafThrottle(
    (c: Clip, pos: { x: number; y: number } | null, scale: number | null, rot: number | null) => {
      const ops: Promise<void>[] = [];
      if (pos) ops.push(setAnim(c, 'kind.visual.position', pos));
      if (scale !== null) ops.push(setAnim(c, 'kind.visual.scale', { x: scale, y: scale }));
      if (rot !== null) ops.push(setAnim(c, 'kind.visual.rotation', rot));
      void Promise.all(ops);
    },
  );

  const startDrag = (e: PointerEvent, mode: 'move' | 'scale' | 'rotate'): void => {
    const c = selected();
    const b0 = box();
    const vis = c ? visual(c) : null;
    if (!c || !b0 || !vis) return;
    e.preventDefault();
    e.stopPropagation();
    const targetEl = e.currentTarget as Element;
    targetEl.setPointerCapture(e.pointerId);
    void beginTxn(mode === 'move' ? 'Move' : mode === 'scale' ? 'Scale' : 'Rotate');
    const v = view();
    const rw = Math.max(1, v.rw);
    const rh = Math.max(1, v.rh);
    const t = localTime(c);
    const pStart = evalV(vis.position, t);
    const pos0 = { x: pStart.x, y: pStart.y };
    const sStart = evalV(vis.scale, t);
    const scale0 = { x: sStart.x, y: sStart.y };
    const x0 = e.clientX;
    const y0 = e.clientY;
    const hostR = host.getBoundingClientRect();
    const cxScreen = hostR.left + b0.cx;
    const cyScreen = hostR.top + b0.cy;
    const d0 = Math.hypot(x0 - cxScreen, y0 - cyScreen);
    const a0 = Math.atan2(y0 - cyScreen, x0 - cxScreen);
    let finished = false;
    const move = (ev: PointerEvent): void => {
      if (mode === 'move') {
        let px = pos0.x + ((ev.clientX - x0) / rw) * 2;
        let py = pos0.y + ((ev.clientY - y0) / rh) * 2;
        const snap = !ev.ctrlKey;
        const gv = snap && Math.abs(px) < 0.02;
        const gh = snap && Math.abs(py) < 0.03;
        if (gv) px = 0;
        if (gh) py = 0;
        setGuides({ v: gv, h: gh });
        setDrag({ ...b0, cx: v.rx + rw * 0.5 * (1 + px), cy: v.ry + rh * 0.5 * (1 + py) });
        sendTransform(c, { x: px, y: py }, null, null);
      } else if (mode === 'scale') {
        const d = Math.hypot(ev.clientX - cxScreen, ev.clientY - cyScreen);
        const factor = Math.max(0.05 / Math.max(0.01, Math.abs(scale0.x)), d / Math.max(1, d0));
        const sx = Math.max(0.05, Math.abs(scale0.x) * factor) * (scale0.x < 0 ? -1 : 1);
        setDrag({
          ...b0,
          w: (b0.w * Math.abs(sx)) / Math.max(0.01, Math.abs(scale0.x)),
          h: (b0.h * Math.abs(sx)) / Math.max(0.01, Math.abs(scale0.x)),
        });
        sendTransform(c, null, sx, null);
      } else {
        let deg = b0.rot + ((Math.atan2(ev.clientY - cyScreen, ev.clientX - cxScreen) - a0) * 180) / Math.PI;
        if (ev.shiftKey) deg = Math.round(deg / 15) * 15;
        setDrag({ ...b0, rot: deg });
        sendTransform(c, null, null, Math.round(deg * 10) / 10);
      }
    };
    const up = (): void => {
      if (finished) return;
      finished = true;
      targetEl.removeEventListener('pointermove', move as EventListener);
      targetEl.removeEventListener('pointercancel', up);
      targetEl.removeEventListener('lostpointercapture', up);
      window.removeEventListener('pointerup', up);
      sendTransform.flush();
      setGuides({ v: false, h: false });
      void commitTxn().then(() => {
        setDrag(null);
      });
    };
    targetEl.addEventListener('pointermove', move as EventListener);
    targetEl.addEventListener('pointercancel', up);
    targetEl.addEventListener('lostpointercapture', up);
    window.addEventListener('pointerup', up);
  };

  const nudge = (e: KeyboardEvent): void => {
    if (e.code === 'Space' && !e.repeat && document.activeElement === e.currentTarget) {
      setSpaceDown(true);
    }
    const c = selected();
    const vis = c ? visual(c) : null;
    if (!c || !vis || !['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    const step = (e.shiftKey ? 10 : 1) * 2;
    const p = evalV(vis.position, localTime(c));
    const dx = e.key === 'ArrowLeft' ? -step / canvasW() : e.key === 'ArrowRight' ? step / canvasW() : 0;
    const dy = e.key === 'ArrowUp' ? -step / canvasH() : e.key === 'ArrowDown' ? step / canvasH() : 0;
    void setAnim(c, 'kind.visual.position', { x: p.x + dx, y: p.y + dy });
  };

  const sampleEyedropper = (e: PointerEvent): boolean => {
    if (!ui.eyedropperActive) return false;
    const c = selected();
    if (!c || c.kind.type !== 'media' || !c.kind.chromaKey) {
      setUi('eyedropperActive', false);
      return true;
    }
    const hostR = host.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const px = Math.round((e.clientX - hostR.left) * dpr);
    const py = Math.round((e.clientY - hostR.top) * dpr);
    let r = 0;
    let g = 1;
    let b = 0;
    if (frameKind() === 'canvas') {
      const ctx = canvas2d.getContext('2d');
      const d = ctx?.getImageData(
        Math.max(0, Math.min(canvas2d.width - 1, px)),
        Math.max(0, Math.min(canvas2d.height - 1, py)),
        1,
        1,
      ).data;
      if (d) {
        r = srgbToLinear((d[0] ?? 0) / 255);
        g = srgbToLinear((d[1] ?? 0) / 255);
        b = srgbToLinear((d[2] ?? 0) / 255);
      }
    } else {
      const gl = glCanvas.getContext('webgl2');
      if (gl) {
        const buf = new Uint8Array(4);
        const gx = Math.max(0, Math.min(glCanvas.width - 1, px));
        const gy = Math.max(0, Math.min(glCanvas.height - 1, glCanvas.height - 1 - py));
        gl.readPixels(gx, gy, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, buf);
        r = srgbToLinear((buf[0] ?? 0) / 255);
        g = srgbToLinear((buf[1] ?? 0) / 255);
        b = srgbToLinear((buf[2] ?? 0) / 255);
      }
    }
    void setProp(c, 'kind.chromaKey.color', { r, g, b, a: 1 });
    setUi('eyedropperActive', false);
    return true;
  };

  const onStageWheel = (e: WheelEvent): void => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    const next = Math.max(0.25, Math.min(8, zoom() * Math.exp(-e.deltaY * 0.002)));
    setZoom(next);
  };

  const onStagePointerDown = (e: PointerEvent): void => {
    if (sampleEyedropper(e)) return;
    if (spaceDown() || e.button === 1) {
      e.preventDefault();
      host.setPointerCapture(e.pointerId);
      const x0 = e.clientX;
      const y0 = e.clientY;
      const p0 = pan();
      const move = (ev: PointerEvent): void => {
        setPan({ x: p0.x + (ev.clientX - x0), y: p0.y + (ev.clientY - y0) });
      };
      const up = (): void => {
        host.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
      };
      host.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
      return;
    }
    pickLayer(e);
  };

  const startMaskDrag = (e: PointerEvent, mode: 'center' | 'size' | 'rotate' | 'feather'): void => {
    const c = selected();
    if (!c || c.kind.type !== 'media' || !c.kind.mask) return;
    const mask = c.kind.mask;
    e.preventDefault();
    e.stopPropagation();
    const targetEl = e.currentTarget as Element;
    targetEl.setPointerCapture(e.pointerId);
    void beginTxn(`Mask ${mode}`);
    const t = localTime(c);
    const v = view();
    const rw = Math.max(1, v.rw);
    const rh = Math.max(1, v.rh);
    const cStart = evalV(mask.center, t);
    const sStart = evalV(mask.size, t);
    const c0 = { x: cStart.x, y: cStart.y };
    const s0 = { x: sStart.x, y: sStart.y };
    const r0 = evalF(mask.rotation, t);
    const f0 = evalF(mask.feather, t);
    const x0 = e.clientX;
    const y0 = e.clientY;
    const send = rafThrottle((dx: number, dy: number, shift: boolean) => {
      if (mode === 'center') {
        void setAnim(c, 'kind.mask.center', { x: c0.x + (dx / rw) * 2, y: c0.y + (dy / rh) * 2 });
      } else if (mode === 'size') {
        void setAnim(c, 'kind.mask.size', {
          x: Math.max(0.02, Math.min(2, s0.x + (dx / rw) * 2)),
          y: Math.max(0.02, Math.min(2, s0.y + (dy / rh) * 2)),
        });
      } else if (mode === 'rotate') {
        let deg = r0 + dx * 0.6;
        if (shift) deg = Math.round(deg / 15) * 15;
        void setAnim(c, 'kind.mask.rotation', Math.round(deg * 10) / 10);
      } else {
        void setAnim(c, 'kind.mask.feather', Math.max(0, Math.min(100, f0 + dy * 0.4)));
      }
    });
    let finished = false;
    const move = (ev: PointerEvent): void => send(ev.clientX - x0, ev.clientY - y0, ev.shiftKey);
    const up = (): void => {
      if (finished) return;
      finished = true;
      targetEl.removeEventListener('pointermove', move as EventListener);
      targetEl.removeEventListener('pointercancel', up);
      targetEl.removeEventListener('lostpointercapture', up);
      window.removeEventListener('pointerup', up);
      send.flush();
      void commitTxn();
    };
    targetEl.addEventListener('pointermove', move as EventListener);
    targetEl.addEventListener('pointercancel', up);
    targetEl.addEventListener('lostpointercapture', up);
    window.addEventListener('pointerup', up);
  };

  const maskOverlay = (): {
    cx: number;
    cy: number;
    rx: number;
    ry: number;
    rot: number;
    feather: number;
    shape: string;
  } | null => {
    const c = selected();
    if (!c || c.kind.type !== 'media' || !c.kind.mask) return null;
    const m = c.kind.mask;
    const t = localTime(c);
    const ctr = evalV(m.center, t);
    const sz = evalV(m.size, t);
    const rot = evalF(m.rotation, t);
    const feather = evalF(m.feather, t);
    const v = view();
    return {
      cx: v.rx + v.rw * 0.5 * (1 + ctr.x),
      cy: v.ry + v.rh * 0.5 * (1 + ctr.y),
      rx: Math.max(8, (sz.x * v.rw) / 2),
      ry: Math.max(8, (sz.y * v.rh) / 2),
      rot,
      feather,
      shape: m.shape,
    };
  };

  const motionPath = (): { id: string; t: number; x: number; y: number }[] => {
    const c = selected();
    const vis = c ? visual(c) : null;
    if (!c || !vis || (vis.position.keyframes?.length ?? 0) < 2) return [];
    const v = view();
    return (vis.position.keyframes ?? []).map((kf) => ({
      id: kf.id,
      t: c.start + kf.t,
      x: v.rx + v.rw * 0.5 * (1 + kf.value.x),
      y: v.ry + v.rh * 0.5 * (1 + kf.value.y),
    }));
  };

  const openInlineText = (): void => {
    const c = selected();
    if (!c || c.kind.type !== 'text' || playing()) return;
    // The editor's placement is captured when it opens, so it stays put (and
    // keeps the user's typing) even if the playhead or overlays change.
    setTextEdit({ clipId: c.id, text: c.kind.content, style: inlineStyle() });
  };

  const commitInlineText = (): void => {
    const ed = textEdit();
    setTextEdit(null);
    if (!ed) return;
    const c = project.clips[ed.clipId];
    if (c && c.kind.type === 'text' && c.kind.content !== ed.text) {
      void setProp(c, 'kind.content', ed.text);
    }
  };
  // Leaving the clip (selection change, playback) commits what was typed.
  createEffect(
    on([() => ui.selection[0], playing], ([id, isPlaying]) => {
      const ed = textEdit();
      if (ed && (id !== ed.clipId || isPlaying)) commitInlineText();
    }),
  );

  const sourceAsset = () => (ui.sourcePreviewId ? project.media[ui.sourcePreviewId] : undefined);

  const pickLayer = (e: MouseEvent): void => {
    const v = view();
    const hostR = host.getBoundingClientRect();
    const x = ((e.clientX - hostR.left - v.rx) / v.rw) * 2 - 1;
    const y = ((e.clientY - hostR.top - v.ry) / v.rh) * 2 - 1;
    const selectFrom = (f: FrameEval): void => {
      const visuals = f.layers.filter((l): l is { type: 'visual' } & VisualLayer => l.type === 'visual').reverse();
      const hit = visuals.find(
        (l) =>
          Math.abs(x - l.transform.position.x) < Math.abs(l.transform.scale.x) &&
          Math.abs(y - l.transform.position.y) < Math.abs(l.transform.scale.y),
      );
      if (hit) setUi('selection', [hit.clip]);
    };
    const ph = playhead();
    const ver = project.version;
    const cached = evaluated();
    if (cached && cached.ver === ver && cached.t === ph) {
      selectFrom(cached.frame);
      return;
    }
    void api()
      .evaluate(ph)
      .then((frame) => {
        setEvaluated({ ver, t: ph, frame });
        selectFrom(frame);
      });
  };

  const ratioMenu = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left - 60,
      y: r.top - 340,
      items: RATIOS.map((x) => ({
        label: x.label,
        checked: project.settings?.canvas.preset === x.id,
        action: () => {
          const s = project.settings;
          if (!s) return;
          const short = Math.min(s.canvas.width, s.canvas.height);
          const rv = RATIO_VALUE[x.id];
          const even = (n: number): number => Math.round(n / 2) * 2;
          const size = rv
            ? rv >= 1
              ? { width: even(short * rv), height: short }
              : { width: short, height: even(short / rv) }
            : { width: s.canvas.width, height: s.canvas.height };
          void run({ type: 'setProjectSettings', settings: { ...s, canvas: { ...size, preset: x.id } } });
        },
      })),
    });
  };

  const hamburger = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.right - 220,
      y: r.bottom + 4,
      items: [
        {
          label: 'Preview quality',
          submenu: (['full', 'half', 'quarter'] as const).map((q) => ({
            label: capitalize(q),
            checked: ui.quality === q,
            action: () => setUi('quality', q),
          })),
        },
        { label: 'Safe zones', checked: ui.safeZones, action: () => setUi('safeZones', !ui.safeZones) },
        {
          label: 'Grid (rule of thirds)',
          checked: ui.gridOverlay,
          action: () => setUi('gridOverlay', !ui.gridOverlay),
        },
        {
          label: 'Performance overlay',
          checked: ui.debugOverlay,
          action: () => setUi('debugOverlay', !ui.debugOverlay),
        },
      ],
    });
  };

  const activeRatioLabel = (): string => {
    const preset = project.settings?.canvas.preset ?? 'original';
    return RATIOS.find((r) => r.id === preset)?.label ?? preset;
  };

  const totalDur = (): number => sourceAsset()?.info.duration ?? duration();
  const scrubPct = (): number => {
    const d = totalDur();
    return d > 0 ? Math.max(0, Math.min(1, playhead() / d)) : 0;
  };
  const onScrubDown = (e: PointerEvent): void => {
    const d = totalDur();
    if (d <= 0) return;
    const bar = e.currentTarget as HTMLElement;
    bar.setPointerCapture(e.pointerId);
    if (playing()) pause();
    const update = (clientX: number, scrub: boolean): void => {
      const r = bar.getBoundingClientRect();
      const frac = Math.max(0, Math.min(1, (clientX - r.left) / Math.max(1, r.width)));
      seek(Math.round(frac * d), scrub);
    };
    update(e.clientX, true);
    const move = (ev: PointerEvent): void => update(ev.clientX, true);
    const up = (ev: PointerEvent): void => {
      bar.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      update(ev.clientX, false);
    };
    bar.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  };

  const zoomMenu = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left,
      y: r.top - 175,
      items: [
        { label: 'Fit', checked: zoom() === 1 && pan().x === 0 && pan().y === 0, action: resetView },
        { label: '50%', checked: Math.abs(zoom() - 0.5) < 0.01, action: () => setZoom(0.5) },
        { label: '100%', checked: Math.abs(zoom() - 1) < 0.01, action: () => setZoom(1) },
        { label: '150%', checked: Math.abs(zoom() - 1.5) < 0.01, action: () => setZoom(1.5) },
        { label: '200%', checked: Math.abs(zoom() - 2) < 0.01, action: () => setZoom(2) },
      ],
    });
  };

  const meterBars = (level: number): number => Math.min(5, Math.max(0, Math.round(Math.pow(level, 0.55) * 5)));

  const inlineStyle = (): JSX.CSSProperties => {
    const c = selected();
    const b = box();
    // Centered on the text box and slightly larger, so it fully covers the
    // rendered text while editing; grows with the content.
    const base: JSX.CSSProperties = {
      left: `${b?.cx ?? 0}px`,
      top: `${b?.cy ?? 0}px`,
      'min-width': `${Math.max(120, (b?.w ?? 120) + 24)}px`,
      'min-height': `${Math.max(32, (b?.h ?? 40) + 12)}px`,
      'max-width': `${Math.max(200, view().rw - 16)}px`,
      transform: `translate(-50%, -50%) rotate(${b?.rot ?? 0}deg)`,
      display: 'flex',
      'align-items': 'center',
      'justify-content': 'center',
    };
    if (c && c.kind.type === 'text') {
      const v = view();
      const k = v.rw / Math.max(1, canvasW());
      const ref = Math.min(canvasW(), canvasH()) / 1080;
      const sc = evalV(c.kind.visual.scale, localTime(c)).x;
      base['font-family'] = cssFontFamily(c.kind.style.fontFamily);
      base['font-size'] = `${Math.max(12, Math.min(72, c.kind.style.fontSize * ref * k * Math.abs(sc)))}px`;
      base['font-weight'] = c.kind.style.bold ? 700 : 400;
      base['font-style'] = c.kind.style.italic ? 'italic' : 'normal';
      base['text-align'] = c.kind.style.align;
    }
    return base;
  };

  return (
    <div
      class={`player ${ui.fullscreen ? 'fullscreen' : ''}`}
      tabIndex={0}
      onKeyDown={nudge}
      onKeyUp={(e) => {
        if (e.code === 'Space') setSpaceDown(false);
      }}
    >
      <div class="panel-title">
        <Show when={sourceAsset()} fallback={<>{t('player')}</>}>
          {(asset) => (
            <span class="src-banner">
              <span class="badge-src">Source</span>
              <span class="trunc">{asset().name}</span>
              <button
                class="chip"
                onClick={() => {
                  const a = asset();
                  setUi('sourcePreviewId', null);
                  void addMedia(a);
                }}
              >
                Insert
              </button>
              <button
                class="chip"
                title="Close preview and return to timeline"
                onClick={() => {
                  setUi('sourcePreviewId', null);
                  setUi('mediaSelection', []);
                }}
              >
                <Icon name="X" size={11} /> Close
              </button>
            </span>
          )}
        </Show>
        <span class="dim-pill mono" title="Canvas dimensions and frame rate">
          {canvasW()}×{canvasH()} · {Math.round(fpsValue(fps()) * 100) / 100}fps
        </span>
        <Show when={zoom() !== 1}>
          <span class="zoom-badge mono" onClick={resetView} title="Reset zoom (Alt+Shift+Z)">
            {Math.round(zoom() * 100)}%
          </span>
        </Show>
        <span style={{ 'margin-left': 'auto' }} />
        <Show when={project.multicam.length > 0}>
          <button
            class={`chip angles-btn ${ui.multicamView ? 'on' : ''}`}
            title="Angle viewer (Alt+Shift+V): show all camera angles, press 1–9 to cut"
            onClick={() => toggleMulticamView()}
          >
            <Icon name="LayoutGrid" size={12} /> Angles
          </button>
        </Show>
        <button class="icon-btn" aria-label="Player menu" onClick={hamburger}>
          <Icon name="Menu" />
        </button>
      </div>
      <div
        class={`stage ${ui.eyedropperActive ? 'eyedropper' : spaceDown() ? 'panning' : ''}`}
        ref={host}
        onPointerDown={onStagePointerDown}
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
                      title={`Cut to ${ang.name} (${i() + 1})`}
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
          <Show when={guides().v}>
            <line
              x1={view().rx + view().rw / 2}
              y1={view().ry}
              x2={view().rx + view().rw / 2}
              y2={view().ry + view().rh}
              class="guide"
            />
          </Show>
          <Show when={guides().h}>
            <line
              x1={view().rx}
              y1={view().ry + view().rh / 2}
              x2={view().rx + view().rw}
              y2={view().ry + view().rh / 2}
              class="guide"
            />
          </Show>
          <Show when={!playing() && motionPath().length >= 2}>
            <polyline
              points={motionPath()
                .map((p) => `${p.x},${p.y}`)
                .join(' ')}
              class="motion-path"
            />
            <For each={motionPath()}>
              {(p) => (
                <circle
                  cx={p.x}
                  cy={p.y}
                  r={4.5}
                  class="motion-dot"
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    seek(p.t);
                  }}
                />
              )}
            </For>
          </Show>
          <Show when={!playing() && !textEdit() && box()}>
            {(b) => (
              <g transform={`translate(${b().cx} ${b().cy}) rotate(${b().rot})`}>
                <rect
                  x={-b().w / 2}
                  y={-b().h / 2}
                  width={b().w}
                  height={b().h}
                  class="bbox"
                  onPointerDown={(e) => startDrag(e, 'move')}
                  onDblClick={openInlineText}
                />
                <For
                  each={
                    [
                      [-1, -1],
                      [1, -1],
                      [-1, 1],
                      [1, 1],
                    ] as const
                  }
                >
                  {([sx, sy]) => (
                    <circle
                      cx={(sx * b().w) / 2}
                      cy={(sy * b().h) / 2}
                      r={5}
                      class="handle"
                      onPointerDown={(e) => startDrag(e, 'scale')}
                    />
                  )}
                </For>
                <g
                  transform={`translate(0 ${b().h / 2 + 22})`}
                  class="rotate"
                  onPointerDown={(e) => startDrag(e, 'rotate')}
                >
                  <circle r={9} />
                  <path d="M -4 -1 A 4 4 0 1 1 1 4" fill="none" stroke="#111" stroke-width="1.6" />
                </g>
              </g>
            )}
          </Show>
          <Show when={!playing() && maskOverlay()}>
            {(m) => (
              <g transform={`translate(${m().cx} ${m().cy}) rotate(${m().rot})`}>
                <Show
                  when={m().shape === 'circle'}
                  fallback={
                    <rect
                      x={-m().rx}
                      y={-m().ry}
                      width={m().rx * 2}
                      height={m().ry * 2}
                      class="mask-outline"
                      onPointerDown={(e) => startMaskDrag(e, 'center')}
                    />
                  }
                >
                  <ellipse
                    rx={m().rx}
                    ry={m().ry}
                    class="mask-outline"
                    onPointerDown={(e) => startMaskDrag(e, 'center')}
                  />
                </Show>
                <circle
                  cx={m().rx}
                  cy={m().ry}
                  r={5}
                  class="mask-handle"
                  onPointerDown={(e) => startMaskDrag(e, 'size')}
                />
                <circle
                  cx={0}
                  cy={-m().ry - 16}
                  r={5}
                  class="mask-handle"
                  onPointerDown={(e) => startMaskDrag(e, 'rotate')}
                />
                <polygon
                  points={`0,${m().ry + 10 + m().feather * 0.4} -5,${m().ry + 18 + m().feather * 0.4} 5,${m().ry + 18 + m().feather * 0.4}`}
                  class="mask-feather"
                  onPointerDown={(e) => startMaskDrag(e, 'feather')}
                />
              </g>
            )}
          </Show>
        </svg>
        <Show when={textEdit()?.clipId}>
          <div
            class="inline-text-edit"
            dir="auto"
            contentEditable="plaintext-only"
            spellcheck={false}
            role="textbox"
            aria-multiline="true"
            aria-label="Edit text"
            ref={(el) => {
              el.innerText = textEdit()?.text ?? '';
              onCleanup(() => {
                // Unmounted without a blur (WebKit): keep what was typed.
                if (textEdit()) commitInlineText();
              });
              requestAnimationFrame(() => {
                el.focus();
                const r = document.createRange();
                r.selectNodeContents(el);
                const sel = window.getSelection();
                sel?.removeAllRanges();
                sel?.addRange(r);
              });
            }}
            style={textEdit()?.style}
            onInput={(e) => {
              const ed = textEdit();
              if (ed) setTextEdit({ ...ed, text: e.currentTarget.innerText.replace(/\n$/, '') });
            }}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === 'Escape') setTextEdit(null);
              else if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                commitInlineText();
              }
            }}
            onPointerDown={(e) => e.stopPropagation()}
            onBlur={commitInlineText}
          />
          <div
            class="inline-text-hint"
            style={{
              left: textEdit()?.style.left,
              top: `calc(${String(textEdit()?.style.top ?? '0px')} - ${String(textEdit()?.style['min-height'] ?? '32px')} / 2)`,
            }}
          >
            Enter to apply · Shift+Enter new line · Esc to cancel
          </div>
        </Show>
        <Show when={ui.debugOverlay}>
          <div class="debug mono">
            fps {stats().fps.toFixed(1)} · upload {stats().upload.toFixed(2)} ms · render {stats().render.toFixed(2)} ms
            · ring {ring.length} · drop {stats().dropped} · xrun {stats().underruns}
          </div>
        </Show>
        <Show when={sourceAsset()?.kind === 'audio'}>
          <div class="audio-preview-card" onPointerDown={(e) => e.stopPropagation()}>
            <div class="audio-preview-icon">
              <Icon name="AudioLines" size={30} />
            </div>
            <div class="audio-preview-name">{sourceAsset()?.name}</div>
            <div class="audio-preview-meta mono muted">
              {formatTimecode(playhead(), fps())} / {formatTimecode(sourceAsset()?.info.duration ?? 0, fps())}
            </div>
            <div class="audio-preview-actions">
              <button class="btn primary sm" onClick={togglePlay}>
                <Icon name={playing() ? 'Pause' : 'Play'} size={13} /> {playing() ? 'Pause' : 'Play'}
              </button>
              <button
                class="btn sm"
                onClick={() => {
                  setUi('sourcePreviewId', null);
                  setUi('mediaSelection', []);
                }}
              >
                <Icon name="X" size={13} /> Close preview
              </button>
            </div>
            <div class="audio-preview-hint muted">Tap the item again to hide preview</div>
          </div>
        </Show>
        <Show when={!Object.keys(project.clips).length && !sourceAsset()}>
          <div class="empty muted">
            <span class="empty-dims mono">
              {canvasW()} × {canvasH()} ({activeRatioLabel()})
            </span>
            <span>Import media and drag it to the timeline</span>
          </div>
        </Show>
      </div>
      <div class="pscrub" onPointerDown={onScrubDown} title="Scrub playback">
        <div class="pscrub-ticks" />
        <div class="pscrub-fill" style={{ width: `${scrubPct() * 100}%` }} />
        <div class="pscrub-head" style={{ left: `${scrubPct() * 100}%` }} />
      </div>
      <div class="pfooter">
        <div class="pleft">
          <Show
            when={tcEdit()}
            fallback={
              <span class="tc cur mono" title="Click to type a timecode" onClick={() => setTcEdit(true)}>
                {formatTimecode(playhead(), fps())}
              </span>
            }
          >
            <input
              class="tc-input mono"
              ref={(el) => setTimeout(() => el.select(), 0)}
              value={formatTimecode(playhead(), fps())}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === 'Enter') {
                  const v = parseTimecode(e.currentTarget.value, fps());
                  if (v !== null) seek(v);
                  setTcEdit(false);
                } else if (e.key === 'Escape') setTcEdit(false);
              }}
              onBlur={() => setTcEdit(false)}
            />
          </Show>
          <span class="tc-sep muted">/</span>
          <span class="tc mono muted">{formatTimecode(totalDur(), fps())}</span>
          <div class="pmeters" title="Audio output level">
            <div class="pmeter-col">
              <For each={[4, 3, 2, 1, 0]}>
                {(idx) => (
                  <span
                    class={`seg ${idx < meterBars(meters().peakL) ? (idx >= 4 ? 'hot' : idx >= 3 ? 'warn' : 'on') : ''}`}
                  />
                )}
              </For>
            </div>
            <div class="pmeter-col">
              <For each={[4, 3, 2, 1, 0]}>
                {(idx) => (
                  <span
                    class={`seg ${idx < meterBars(meters().peakR) ? (idx >= 4 ? 'hot' : idx >= 3 ? 'warn' : 'on') : ''}`}
                  />
                )}
              </For>
            </div>
          </div>
        </div>
        <div class="pcenter">
          <button
            class="icon-btn"
            aria-label="Previous frame"
            title="Previous frame (Left)"
            onClick={() => stepFrames(-1)}
          >
            <Icon name="SkipBack" size={14} />
          </button>
          <button
            class="icon-btn play-btn"
            aria-label={playing() ? 'Pause' : 'Play'}
            title="Play / Pause (Space)"
            onClick={togglePlay}
          >
            <Icon name={playing() ? 'Pause' : 'Play'} size={17} />
          </button>
          <button class="icon-btn" aria-label="Next frame" title="Next frame (Right)" onClick={() => stepFrames(1)}>
            <Icon name="SkipForward" size={14} />
          </button>
        </div>
        <div class="pright">
          <button
            class="chip"
            title="Preview quality"
            onClick={() =>
              setUi('quality', ui.quality === 'full' ? 'half' : ui.quality === 'half' ? 'quarter' : 'full')
            }
          >
            {ui.quality === 'full' ? 'Full' : ui.quality === 'half' ? 'Half' : '¼'}
          </button>
          <button class="chip mono" title="Preview zoom" onClick={zoomMenu}>
            {zoom() === 1 ? 'Fit' : `${Math.round(zoom() * 100)}%`}
          </button>
          <button class="chip" title="Canvas aspect ratio" onClick={ratioMenu}>
            {activeRatioLabel()}
          </button>
          <button
            class={`icon-btn ${ui.gridOverlay ? 'active' : ''}`}
            aria-label="Grid"
            title="Grid (rule of thirds)"
            onClick={() => setUi('gridOverlay', !ui.gridOverlay)}
          >
            <Icon name="Grid3x3" size={15} />
          </button>
          <button
            class="icon-btn"
            aria-label="Fullscreen"
            title="Fullscreen (Ctrl+Shift+F)"
            onClick={() => setUi('fullscreen', !ui.fullscreen)}
          >
            <Icon name={ui.fullscreen ? 'Minimize2' : 'Maximize2'} size={15} />
          </button>
        </div>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
