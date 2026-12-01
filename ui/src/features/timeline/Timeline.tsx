import { capitalize, rafThrottle } from '../../core/util';
import { allKeyframeTimes, setAnim, setProp } from '../../core/props';
import { For, Show, createEffect, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon, type IconName } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { Filmstrip } from '../../core/ipc/backend';
import type { Command, MediaAsset, TrackTarget } from '../../core/ipc/model';
import { clipsOf, duration, fps, project, trackList, type ClipState } from '../../core/store/project';
import { select, setUi, ui } from '../../core/store/ui';
import { playhead, playing } from '../../core/store/playback';
import { runCommand, shortcutLabel } from '../../core/commands/registry';
import { FLICKS_PER_SECOND, fpsValue, frameDuration } from '../../core/time';
import { catalog } from '../../core/catalog';
import { t } from '../../core/i18n';
import {
  HEADER_W,
  RULER_H,
  SCROLLBAR,
  fracToDb,
  hitTest,
  layoutTracks,
  timeToX,
  trackAt,
  volumeLineY,
  volumeRail,
  xToTime,
  type LayoutTrack,
} from './geometry';
import { collectCandidates, snapEdges } from './snapping';
import { themeVersion } from '../../core/theme';
import { drawBackground, drawClips, drawOverlay, setupCanvas, type ClipDraw, type View } from './render';
import './timeline.css';
import { ScrollBar } from './ScrollBar';
import { askText } from '../../components/Prompt';

// ---------------------------------------------------------------- media visuals cache

const filmstrips = new Map<string, { strip: Filmstrip; images: HTMLImageElement[] } | 'loading' | null>();
const waves = new Map<string, Int8Array | 'loading' | null>();
let requestRedraw = (): void => {};

function filmstripOf(id: string): { strip: Filmstrip; images: HTMLImageElement[] } | null {
  const v = filmstrips.get(id);
  if (v === undefined) {
    const m = project.media[id];
    if (!m || (m.kind !== 'video' && m.kind !== 'image' && m.kind !== 'animatedImage')) return null;
    filmstrips.set(id, 'loading');
    void api()
      .filmstrip(m)
      .then((strip) => {
        if (!strip) return filmstrips.set(id, null);
        const images = strip.sheets.map((s) => {
          const img = new Image();
          img.onload = () => requestRedraw();
          img.src = s;
          return img;
        });
        filmstrips.set(id, { strip, images });
        requestRedraw();
      });
    return null;
  }
  return v === 'loading' ? null : v;
}

function waveOf(id: string): Int8Array | null {
  const v = waves.get(id);
  if (v === undefined) {
    const m = project.media[id];
    if (!m?.info.hasAudio) return null;
    waves.set(id, 'loading');
    void api()
      .waveform(m)
      .then((w) => {
        waves.set(id, w);
        requestRedraw();
      });
    return null;
  }
  return v === 'loading' ? null : v;
}

const keyframeTimes = (c: ClipState): number[] => allKeyframeTimes(c);

// ---------------------------------------------------------------- drag state

type Drag =
  | { kind: 'none' }
  | { kind: 'press'; clipId: string; x0: number; y0: number; additive: boolean }
  | {
      kind: 'move';
      ids: string[];
      x0: number;
      y0: number;
      delta: number;
      targetTrack: TrackTarget | null;
      guide: number | null;
      dropY: number | null;
    }
  | { kind: 'trim'; clipId: string; edge: 'start' | 'end'; mode: 'trim' | 'roll'; time: number; guide: number | null }
  | { kind: 'slip'; clipId: string; x0: number; delta: number }
  | { kind: 'marquee'; x0: number; y0: number; x1: number; y1: number }
  | { kind: 'scrub' }
  | { kind: 'transition'; clipId: string; x0: number; dur0: number; dur: number }
  | { kind: 'volume'; clipId: string; volTop: number; volBot: number; db: number; x: number; y: number }
  | { kind: 'fade'; clipId: string; side: 'in' | 'out'; dur: number; x: number; y: number };

export function Timeline(): JSX.Element {
  let wrap!: HTMLDivElement;
  let bg!: HTMLCanvasElement;
  let content!: HTMLCanvasElement;
  let overlay!: HTMLCanvasElement;
  const [size, setSize] = createSignal({ w: 800, h: 300 });
  const [layout, setLayout] = createSignal<LayoutTrack[]>([]);
  const [contentH, setContentH] = createSignal(0);
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [frameMs, setFrameMs] = createSignal(0);
  let drag: Drag = { kind: 'none' };
  let skimmer: number | null = null;
  let razor: { x: number; y0: number; y1: number } | null = null;
  let hoveredVolClip: string | null = null;
  let lastVolClick: { clipId: string; at: number } | null = null;
  let dropPreview: { time: number; trackY: number } | null = null;
  // `dragover` fires continuously (~50 ms) while a drag hovers the timeline.
  // WebKitGTK often skips `dragleave`/`drop` (cancelled drags, OS file drops
  // handled natively by Tauri), which left the drop box painted forever.
  let dropTimer = 0;
  const clearDropPreview = (): void => {
    window.clearTimeout(dropTimer);
    if (!dropPreview) return;
    dropPreview = null;
    schedule();
  };
  let dirtyBg = true;
  let dirtyContent = true;
  let raf = 0;

  const sendVolume = rafThrottle((c: ClipState, db: number) => {
    void setAnim(c, 'kind.audio.volumeDb', db);
  });
  const sendFade = rafThrottle((c: ClipState, side: 'in' | 'out', dur: number) => {
    void setProp(c, side === 'in' ? 'kind.audio.fadeIn' : 'kind.audio.fadeOut', Math.round(dur));
  });

  const clipHasAudio = (c: ClipState, lt: LayoutTrack): boolean => {
    if (c.kind.type !== 'media') return false;
    const m = project.media[c.kind.media];
    if (!m?.info.hasAudio || c.kind.audio.muted) return false;
    return lt.kind === 'audio' || c.kind.audioOnly || lt.h >= 44;
  };

  const hitAudioControl = (
    x: number,
    y: number,
    hit: Extract<ReturnType<typeof hitTest>, { kind: 'clip' }>,
  ):
    | { kind: 'volume'; lt: LayoutTrack; clip: ClipState }
    | { kind: 'fade'; side: 'in' | 'out'; clip: ClipState }
    | null => {
    if (ui.tool === 'split' || hit.part !== 'body') return null;
    const c = project.clips[hit.clipId];
    const lt = layout().find((t2) => t2.id === hit.trackId);
    if (!c || !lt || c.kind.type !== 'media' || !clipHasAudio(c, lt)) return null;
    if (project.tracks[c.trackId]?.locked) return null;
    const x0 = timeToX(c.start, ui.pxPerSec, ui.scrollX);
    const x1 = timeToX(c.start + c.duration, ui.pxPerSec, ui.scrollX);
    const w = x1 - x0;
    // Check fade handles on selected audio clips first.
    if ((lt.kind === 'audio' || c.kind.audioOnly) && ui.selection.includes(c.id) && w >= 40) {
      const fiX = x0 + Math.min(w * 0.45, (c.kind.audio.fadeIn / FLICKS_PER_SECOND) * ui.pxPerSec) + 5;
      const foX = x0 + w - Math.min(w * 0.45, (c.kind.audio.fadeOut / FLICKS_PER_SECOND) * ui.pxPerSec) - 5;
      const fy = lt.y + 18;
      if (Math.hypot(x - fiX, y - fy) <= 7) return { kind: 'fade', side: 'in', clip: c };
      if (Math.hypot(x - foX, y - fy) <= 7) return { kind: 'fade', side: 'out', clip: c };
    }
    const vy = volumeLineY(lt, c.kind.audio.volumeDb.base);
    if (Math.abs(y - vy) <= 5) return { kind: 'volume', lt, clip: c };
    return null;
  };

  const view = (): View => ({
    w: size().w,
    h: size().h,
    pxPerSec: ui.pxPerSec,
    scrollX: ui.scrollX,
    dpr: window.devicePixelRatio || 1,
  });
  const schedule = (): void => {
    if (!raf) raf = requestAnimationFrame(paint);
  };
  requestRedraw = (): void => {
    dirtyContent = true;
    schedule();
  };

  // ---- scrolling extents (scroll bars, wheel clamping)
  // Tracks are laid out above the horizontal bar so it never covers a clip.
  const trackAreaH = (): number => Math.max(RULER_H + 1, size().h - SCROLLBAR);
  /** Vertical: track stack plus its 10 px top/bottom margins vs. the visible track area. */
  const maxScrollY = (): number => Math.max(0, contentH() + 20 - (trackAreaH() - RULER_H));
  const vScrollable = (): boolean => maxScrollY() > 0;
  const hView = (): number => Math.max(1, size().w - HEADER_W - (vScrollable() ? SCROLLBAR : 0));
  /** Horizontal: the project plus half a screen of room past its end. */
  const hContent = (): number =>
    Math.max((duration() / FLICKS_PER_SECOND) * ui.pxPerSec + hView() * 0.5, ui.scrollX + hView(), hView());
  const maxScrollX = (): number => Math.max(0, hContent() - hView());
  const setScrollX = (v: number): void => setUi('scrollX', Math.max(0, Math.min(maxScrollX(), v)));
  const setScrollY = (v: number): void => setUi('scrollY', Math.max(0, Math.min(maxScrollY(), v)));

  const relayout = (): void => {
    const tracks = trackList().map((tr) => ({ id: tr.id, kind: tr.kind, isMain: tr.isMain }));
    const l = layoutTracks(tracks, trackAreaH(), ui.scrollY);
    setContentH(l.contentH);
    setLayout(l.tracks);
  };
  // Removing tracks or growing the panel can leave the view scrolled past the
  // content: pull it back so no empty space is stranded at the top.
  createEffect(
    on(maxScrollY, (m) => {
      if (ui.scrollY > m) setUi('scrollY', m);
    }),
  );

  const overrides = (): Map<string, ClipDraw> => {
    const m = new Map<string, ClipDraw>();
    const d = drag;
    if (d.kind === 'move') {
      for (const id of d.ids) {
        const c = project.clips[id];
        if (!c) continue;
        let trackId = c.trackId;
        if (d.targetTrack?.type === 'existing' && id === d.ids[0]) trackId = d.targetTrack.id;
        m.set(id, { clip: { ...c, trackId }, start: Math.max(0, c.start + d.delta), ghost: true });
      }
    } else if (d.kind === 'trim') {
      const c = project.clips[d.clipId];
      if (c) {
        if (d.edge === 'start') m.set(c.id, { clip: c, start: d.time, duration: c.start + c.duration - d.time });
        else m.set(c.id, { clip: c, duration: d.time - c.start });
      }
    } else if (d.kind === 'volume') {
      const c = project.clips[d.clipId];
      if (c) m.set(c.id, { clip: c, volumeDb: d.db });
    } else if (d.kind === 'fade') {
      const c = project.clips[d.clipId];
      if (c) m.set(c.id, d.side === 'in' ? { clip: c, fadeIn: d.dur } : { clip: c, fadeOut: d.dur });
    }
    return m;
  };

  const paint = (): void => {
    raf = 0;
    const t0 = performance.now();
    const v = view();
    const tracks = layout();
    const tBg = performance.now();
    if (dirtyBg) {
      const ctx = setupCanvas(bg, v);
      if (ctx) drawBackground(ctx, v, tracks, fpsValue(fps()), project.markers, [ui.inPoint, ui.outPoint]);
      dirtyBg = false;
    }
    const tContent = performance.now();
    lastBreakdown.bg = tContent - tBg;
    if (dirtyContent) {
      const ctx = setupCanvas(content, v);
      if (ctx) {
        drawClips(
          ctx,
          v,
          tracks,
          project.tracks,
          clipsOf,
          new Set(ui.selection),
          ui.selectedTransition,
          overrides(),
          { filmstrip: filmstripOf, waveform: waveOf },
          (id) => {
            const m = project.media[id];
            return m ? { kind: m.kind, missing: m.status !== 'ok', hasAudio: m.info.hasAudio } : null;
          },
          fps(),
          keyframeTimes,
          hoveredVolClip,
        );
        if (!tracks.some((tr) => clipsOf(tr.id).length)) {
          const main = tracks.find((tr) => tr.isMain);
          if (main) {
            ctx.fillStyle = '#232326';
            ctx.beginPath();
            ctx.roundRect(HEADER_W + 10, main.y, v.w - HEADER_W - 20, main.h, 6);
            ctx.fill();
            ctx.fillStyle = '#8e8e93';
            ctx.font = '12.5px Inter, sans-serif';
            ctx.fillText(`🎞  ${t('timeline.empty')}`, HEADER_W + 30, main.y + main.h / 2 + 4);
          }
        }
      }
      dirtyContent = false;
    }
    const tOverlay = performance.now();
    lastBreakdown.content = tOverlay - tContent;
    const octx = setupCanvas(overlay, v);
    if (octx) {
      const d = drag;
      const guide = d.kind === 'move' || d.kind === 'trim' ? d.guide : null;
      const marquee = d.kind === 'marquee' ? d : null;
      const drop = dropPreview
        ? {
            y: dropPreview.trackY,
            x0: timeToX(dropPreview.time, v.pxPerSec, v.scrollX),
            x1: timeToX(dropPreview.time, v.pxPerSec, v.scrollX) + 60,
          }
        : d.kind === 'move' && d.dropY !== null
          ? { y: d.dropY, x0: HEADER_W, x1: v.w }
          : null;
      const hudPill =
        d.kind === 'volume'
          ? {
              x: d.x,
              y: d.y,
              text: d.db <= -59.5 ? 'Volume: Mute' : `Volume: ${d.db > 0 ? '+' : ''}${d.db.toFixed(1)} dB`,
            }
          : d.kind === 'fade'
            ? {
                x: d.x,
                y: d.y,
                text: `${d.side === 'in' ? 'Fade in' : 'Fade out'}: ${(d.dur / FLICKS_PER_SECOND).toFixed(2)}s`,
              }
            : null;
      drawOverlay(
        octx,
        v,
        playhead(),
        ui.previewAxis && !playing() ? skimmer : null,
        guide,
        marquee,
        drop,
        ui.tool === 'split' ? razor : null,
        hudPill,
      );
    }
    lastBreakdown.overlay = performance.now() - tOverlay;
    setFrameMs(performance.now() - t0);
    if (playing()) schedule();
  };

  // Redraw triggers.
  createEffect(
    on([() => project.version, () => ui.selection.length, () => ui.selection[0], () => ui.selectedTransition], () => {
      relayout();
      dirtyContent = true;
      dirtyBg = true;
      schedule();
    }),
  );
  createEffect(
    on(
      [
        () => ui.pxPerSec,
        () => ui.scrollX,
        () => ui.scrollY,
        size,
        () => project.markers.length,
        () => ui.inPoint,
        () => ui.outPoint,
        themeVersion,
      ],
      () => {
        relayout();
        dirtyBg = true;
        dirtyContent = true;
        schedule();
      },
    ),
  );
  createEffect(
    on(playhead, () => {
      schedule();
      // Auto-follow during playback (page scroll).
      if (playing()) {
        const x = timeToX(playhead(), ui.pxPerSec, ui.scrollX);
        if (x > size().w - 40) setUi('scrollX', ui.scrollX + (size().w - HEADER_W) * 0.8);
        if (x < HEADER_W) setUi('scrollX', Math.max(0, (playhead() / FLICKS_PER_SECOND) * ui.pxPerSec - 40));
      }
    }),
  );
  createEffect(on(playing, () => schedule()));

  onMount(() => {
    installBenchHook(() => {
      dirtyBg = true;
      dirtyContent = true;
      paint();
      return frameMs();
    });
    const ro = new ResizeObserver(() => {
      const r = wrap.getBoundingClientRect();
      setSize({ w: r.width, h: r.height });
      A.setTimelineViewportWidth(r.width);
    });
    ro.observe(wrap);
    const onNativeDrop = (ev: Event): void => {
      const detail = (ev as CustomEvent<{ assets: MediaAsset[]; x: number; y: number }>).detail;
      if (!detail?.assets.length) return;
      const r = wrap.getBoundingClientRect();
      const target = dropTarget(detail.x - r.left, detail.y - r.top);
      void (async () => {
        let curTime = target.time;
        for (const a of detail.assets) {
          const track: TrackTarget =
            a.kind === 'audio' ? (target.track.type === 'main' ? { type: 'auto' } : target.track) : target.track;
          await A.addMedia(a, track, curTime);
          curTime += a.kind === 'image' ? 5 * FLICKS_PER_SECOND : Math.max(a.info.duration, frameDuration(fps()));
        }
        requestRedraw();
      })();
    };
    const onNativeDropAny = (): void => clearDropPreview();
    const onBlur = (): void => {
      clearDropPreview();
      cancelDrag();
    };
    window.addEventListener('flickline:native-file-drop', onNativeDrop);
    window.addEventListener('flickline:native-file-drop', onNativeDropAny);
    window.addEventListener('dragend', onNativeDropAny, true);
    window.addEventListener('drop', onNativeDropAny, true);
    window.addEventListener('blur', onBlur);
    onCleanup(() => {
      ro.disconnect();
      cancelAnimationFrame(raf);
      window.clearTimeout(dropTimer);
      window.removeEventListener('flickline:native-file-drop', onNativeDrop);
      window.removeEventListener('flickline:native-file-drop', onNativeDropAny);
      window.removeEventListener('dragend', onNativeDropAny, true);
      window.removeEventListener('drop', onNativeDropAny, true);
      window.removeEventListener('blur', onBlur);
    });
  });

  // ---------------------------------------------------------------- pointer handling

  const local = (e: { clientX: number; clientY: number }): { x: number; y: number } => {
    const r = wrap.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  const candidates = (exclude: Set<string>): number[] =>
    ui.snapping
      ? collectCandidates({
          playhead: playhead(),
          clips: Object.values(project.clips).map((c) => ({
            id: c.id,
            start: c.start,
            duration: c.duration,
            beats: c.kind.type === 'media' ? c.kind.audio.beats : [],
          })),
          exclude,
          markers: project.markers.map((m) => m.time),
        })
      : [];

  const scrubTo = (x: number): void => {
    const time = Math.max(0, xToTime(x, ui.pxPerSec, ui.scrollX));
    A.seek(time, true);
  };

  const onDown = (e: PointerEvent): void => {
    if (e.button === 2) return;
    wrap.focus();
    setUi('focus', 'timeline');
    const { x, y } = local(e);
    if (x < HEADER_W) return;
    wrap.setPointerCapture(e.pointerId);
    // Playhead head / ruler scrub.
    if (y < RULER_H) {
      if (playing()) A.pause();
      drag = { kind: 'scrub' };
      scrubTo(x);
      return;
    }
    // Transition chips.
    const tracks = layout();
    const tr = trackAt(tracks, y);
    if (tr) {
      const list = clipsOf(tr.id);
      for (let i = 0; i + 1 < list.length; i++) {
        const a = list[i];
        const b = list[i + 1];
        if (!a?.transitionOut || !b || a.start + a.duration !== b.start) continue;
        const cx = timeToX(b.start, ui.pxPerSec, ui.scrollX);
        const half = Math.max(7, ((a.transitionOut.duration / FLICKS_PER_SECOND) * ui.pxPerSec) / 2);
        if (Math.abs(x - cx) <= half && Math.abs(y - (tr.y + tr.h / 2)) <= 9) {
          setUi({ selectedTransition: a.id, selection: [], inspectorTab: 'transition' });
          drag = {
            kind: 'transition',
            clipId: a.id,
            x0: x,
            dur0: a.transitionOut.duration,
            dur: a.transitionOut.duration,
          };
          requestRedraw();
          return;
        }
      }
    }
    const hit = hitTest(x, y, tracks, clipsOf, ui.pxPerSec, ui.scrollX);
    if (hit.kind === 'clip') {
      const c = project.clips[hit.clipId];
      if (!c) return;
      if (ui.tool === 'split' && hit.part === 'body') {
        void A.run({ type: 'split', time: xToTime(x, ui.pxPerSec, ui.scrollX), scope: { type: 'clips', ids: [c.id] } });
        return;
      }
      const audioCtrl = hitAudioControl(x, y, hit);
      if (audioCtrl?.kind === 'volume') {
        if (!ui.selection.includes(c.id)) select([c.id]);
        const now = performance.now();
        if (lastVolClick && lastVolClick.clipId === c.id && now - lastVolClick.at < 350) {
          lastVolClick = null;
          void setAnim(c, 'kind.audio.volumeDb', 0);
          requestRedraw();
          return;
        }
        lastVolClick = { clipId: c.id, at: now };
        const [volTop, volBot] = volumeRail(audioCtrl.lt);
        const db = c.kind.type === 'media' ? c.kind.audio.volumeDb.base : 0;
        void A.beginTxn('Volume');
        drag = { kind: 'volume', clipId: c.id, volTop, volBot, db, x, y };
        requestRedraw();
        return;
      }
      if (audioCtrl?.kind === 'fade') {
        if (!ui.selection.includes(c.id)) select([c.id]);
        const dur =
          c.kind.type === 'media' ? (audioCtrl.side === 'in' ? c.kind.audio.fadeIn : c.kind.audio.fadeOut) : 0;
        void A.beginTxn(audioCtrl.side === 'in' ? 'Fade in' : 'Fade out');
        drag = { kind: 'fade', clipId: c.id, side: audioCtrl.side, dur, x, y };
        requestRedraw();
        return;
      }
      if (!ui.selection.includes(c.id)) select(e.shiftKey || e.ctrlKey ? [...ui.selection, c.id] : [c.id]);
      else if (e.ctrlKey && !e.altKey) select(ui.selection.filter((s) => s !== c.id));
      if (hit.part !== 'body') {
        drag = {
          kind: 'trim',
          clipId: c.id,
          edge: hit.part,
          mode: e.altKey ? 'roll' : 'trim',
          time: hit.part === 'start' ? c.start : c.start + c.duration,
          guide: null,
        };
      } else if (e.ctrlKey && e.altKey && c.kind.type === 'media') {
        drag = { kind: 'slip', clipId: c.id, x0: x, delta: 0 };
      } else {
        drag = { kind: 'press', clipId: c.id, x0: x, y0: y, additive: e.shiftKey };
      }
      requestRedraw();
      return;
    }
    if (!e.shiftKey) select([]);
    drag = { kind: 'marquee', x0: x, y0: y, x1: x, y1: y };
    requestRedraw();
  };

  const onMove = (e: PointerEvent): void => {
    const { x, y } = local(e);
    const d = drag;
    if (d.kind === 'none') {
      if (ui.previewAxis && !playing() && x > HEADER_W && y > RULER_H) {
        skimmer = Math.max(0, xToTime(x, ui.pxPerSec, ui.scrollX));
        schedule();
      }
      const tracks = layout();
      const hit = x > HEADER_W ? hitTest(x, y, tracks, clipsOf, ui.pxPerSec, ui.scrollX) : null;
      const audioCtrl = hit?.kind === 'clip' ? hitAudioControl(x, y, hit) : null;
      const nextVolHover = audioCtrl?.kind === 'volume' ? audioCtrl.clip.id : null;
      if (nextVolHover !== hoveredVolClip) {
        hoveredVolClip = nextVolHover;
        requestRedraw();
      }
      if (ui.tool === 'split' && hit?.kind === 'clip') {
        const lt = tracks.find((t2) => t2.id === hit.trackId);
        razor = lt ? { x, y0: lt.y, y1: lt.y + lt.h } : null;
        schedule();
      } else if (razor) {
        razor = null;
        schedule();
      }
      wrap.style.cursor =
        audioCtrl?.kind === 'volume'
          ? 'ns-resize'
          : audioCtrl?.kind === 'fade'
            ? 'ew-resize'
            : hit?.kind === 'clip' && hit.part !== 'body'
              ? 'ew-resize'
              : ui.tool === 'split' && hit?.kind === 'clip'
                ? 'crosshair'
                : 'default';
      return;
    }
    if (d.kind === 'volume') {
      const c = project.clips[d.clipId];
      if (!c) return;
      const span = Math.max(1, d.volBot - d.volTop);
      const frac = (d.volBot - y) / span;
      const db = fracToDb(frac, !e.ctrlKey);
      drag = { ...d, db, x, y };
      sendVolume(c, db);
      requestRedraw();
      return;
    }
    if (d.kind === 'fade') {
      const c = project.clips[d.clipId];
      if (!c) return;
      const x0 = timeToX(c.start, ui.pxPerSec, ui.scrollX);
      const x1 = timeToX(c.start + c.duration, ui.pxPerSec, ui.scrollX);
      const px = d.side === 'in' ? Math.max(0, x - x0) : Math.max(0, x1 - x);
      const maxDur = Math.round(c.duration / 2);
      const dur = Math.min(maxDur, Math.round((px / ui.pxPerSec) * FLICKS_PER_SECOND));
      drag = { ...d, dur, x, y };
      sendFade(c, d.side, dur);
      requestRedraw();
      return;
    }
    if (d.kind === 'scrub') {
      scrubTo(x);
      return;
    }
    if (d.kind === 'press') {
      if (Math.hypot(x - d.x0, y - d.y0) < 4) return;
      const c = project.clips[d.clipId];
      if (project.tracks[c?.trackId ?? '']?.locked) return;
      drag = {
        kind: 'move',
        ids: ui.selection.length ? [...ui.selection] : [d.clipId],
        x0: d.x0,
        y0: d.y0,
        delta: 0,
        targetTrack: null,
        guide: null,
        dropY: null,
      };
      onMove(e);
      return;
    }
    if (d.kind === 'move') {
      let delta = ((x - d.x0) / ui.pxPerSec) * FLICKS_PER_SECOND;
      const moving = d.ids.map((id) => project.clips[id]).filter((c): c is ClipState => !!c);
      const minStart = Math.min(...moving.map((c) => c.start));
      delta = Math.max(-minStart, delta);
      const snap = !e.ctrlKey
        ? snapEdges(
            moving.flatMap((c) => [c.start + delta, c.start + c.duration + delta]),
            candidates(new Set(d.ids)),
            ui.pxPerSec,
            8,
          )
        : { delta: 0, guide: null };
      delta += snap.delta;
      // Vertical: target track or new track in gaps.
      const tracks = layout();
      const primary = moving[0];
      let target: TrackTarget | null = null;
      let dropY: number | null = null;
      if (primary && Math.abs(y - d.y0) > 8) {
        const tr = trackAt(tracks, y);
        if (tr && tr.id !== primary.trackId) target = { type: 'existing', id: tr.id };
        else if (!tr) {
          const below = tracks.find((t2) => t2.y > y);
          const above = [...tracks].reverse().find((t2) => t2.y + t2.h < y);
          if (below) {
            target = { type: 'newAbove', id: below.id };
            dropY = below.y - 3;
          } else if (above) {
            target = { type: 'newBelow', id: above.id };
            dropY = above.y + above.h + 3;
          }
        }
      }
      drag = { ...d, delta, guide: snap.guide, targetTrack: target, dropY };
      requestRedraw();
      return;
    }
    if (d.kind === 'trim') {
      const c = project.clips[d.clipId];
      if (!c) return;
      let time = Math.max(0, xToTime(x, ui.pxPerSec, ui.scrollX));
      const snap = !e.ctrlKey
        ? snapEdges([time], candidates(new Set([c.id])), ui.pxPerSec, 8)
        : { delta: 0, guide: null };
      time += snap.delta;
      const fd = frameDuration(fps());
      if (d.edge === 'start') time = Math.min(time, c.start + c.duration - fd);
      else time = Math.max(time, c.start + fd);
      drag = { ...d, time, guide: snap.guide };
      requestRedraw();
      return;
    }
    if (d.kind === 'slip') {
      drag = { ...d, delta: ((x - d.x0) / ui.pxPerSec) * FLICKS_PER_SECOND };
      return;
    }
    if (d.kind === 'transition') {
      const dur = Math.max(
        0.1 * FLICKS_PER_SECOND,
        d.dur0 + ((Math.abs(x - d.x0) * 2 * Math.sign(x - d.x0)) / ui.pxPerSec) * FLICKS_PER_SECOND,
      );
      drag = { ...d, dur };
      return;
    }
    if (d.kind === 'marquee') {
      drag = { ...d, x1: x, y1: y };
      const x0 = Math.min(d.x0, x);
      const x1 = Math.max(d.x0, x);
      const y0 = Math.min(d.y0, y);
      const y1 = Math.max(d.y0, y);
      const ta = xToTime(x0, ui.pxPerSec, ui.scrollX);
      const tb = xToTime(x1, ui.pxPerSec, ui.scrollX);
      const ids: string[] = [];
      for (const tr of layout()) {
        if (tr.y + tr.h < y0 || tr.y > y1) continue;
        for (const c of clipsOf(tr.id)) if (c.start < tb && c.start + c.duration > ta) ids.push(c.id);
      }
      select(ids);
      schedule();
    }
  };

  /** Abandons a gesture whose pointerup never arrived (capture lost, window blur). */
  const cancelDrag = (): void => {
    const d = drag;
    if (d.kind === 'none') return;
    drag = { kind: 'none' };
    if (d.kind === 'volume' || d.kind === 'fade') void A.commitTxn();
    if (d.kind === 'scrub') api().seek(playhead(), false);
    requestRedraw();
  };

  const onUp = (e: PointerEvent): void => {
    const d = drag;
    drag = { kind: 'none' };
    wrap.releasePointerCapture(e.pointerId);
    if (d.kind === 'scrub') {
      api().seek(playhead(), false);
    } else if (d.kind === 'press') {
      // Plain click: move playhead there (CapCut behavior) unless additive.
      if (!d.additive) A.seek(xToTime(local(e).x, ui.pxPerSec, ui.scrollX));
    } else if (d.kind === 'move' && (Math.abs(d.delta) > 0 || d.targetTrack)) {
      void A.run({ type: 'moveClips', ids: d.ids, delta: Math.round(d.delta), track: d.targetTrack });
    } else if (d.kind === 'trim') {
      const c = project.clips[d.clipId];
      if (c) {
        const list = clipsOf(c.trackId);
        const idx = list.indexOf(c);
        if (d.mode === 'roll') {
          const nb = d.edge === 'end' ? list[idx + 1] : list[idx - 1];
          if (nb) {
            const [l, r] = d.edge === 'end' ? [c, nb] : [nb, c];
            void A.run({ type: 'rollEdit', left: l.id, right: r.id, cut: Math.round(d.time) });
          }
        } else void A.run({ type: 'trimClip', id: c.id, edge: d.edge, newTime: Math.round(d.time), ripple: false });
      }
    } else if (d.kind === 'slip' && d.delta !== 0) {
      void A.run({ type: 'slipClip', id: d.clipId, delta: Math.round(-d.delta) });
    } else if (d.kind === 'transition' && d.dur !== d.dur0) {
      const c = project.clips[d.clipId];
      if (c?.transitionOut)
        void A.run({
          type: 'setTransition',
          clip: c.id,
          transition: { ...c.transitionOut, duration: Math.round(d.dur) },
        });
    } else if (d.kind === 'volume') {
      sendVolume.flush();
      void A.commitTxn();
    } else if (d.kind === 'fade') {
      sendFade.flush();
      void A.commitTxn();
    } else if (d.kind === 'marquee' && Math.abs(d.x1 - d.x0) < 3 && Math.abs(d.y1 - d.y0) < 3) {
      A.seek(xToTime(d.x0, ui.pxPerSec, ui.scrollX));
    }
    requestRedraw();
  };

  const onWheel = (e: WheelEvent): void => {
    e.preventDefault();
    const { x } = local(e);
    if (e.ctrlKey) {
      A.zoom(Math.exp(-e.deltaY * 0.0015), x - HEADER_W);
    } else if (e.shiftKey || e.altKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      setScrollX(ui.scrollX + (e.deltaX || e.deltaY));
    } else {
      setScrollY(ui.scrollY + e.deltaY);
    }
  };

  // ---------------------------------------------------------------- drop from panels

  const dropTarget = (x: number, y: number): { time: number; track: TrackTarget; clipId: string | null } => {
    const time = Math.max(0, xToTime(x, ui.pxPerSec, ui.scrollX));
    const tracks = layout();
    const hit = hitTest(x, y, tracks, clipsOf, ui.pxPerSec, ui.scrollX);
    if (hit.kind === 'clip') {
      const tr = project.tracks[hit.trackId];
      return { time, track: tr?.isMain ? { type: 'main' } : { type: 'existing', id: hit.trackId }, clipId: hit.clipId };
    }
    if (hit.kind === 'track') {
      const tr = project.tracks[hit.trackId];
      return { time, track: tr?.isMain ? { type: 'main' } : { type: 'existing', id: hit.trackId }, clipId: null };
    }
    const main = tracks.find((t2) => t2.isMain);
    if (main && y < main.y) return { time, track: { type: 'newAbove', id: main.id }, clipId: null };
    return { time, track: { type: 'auto' }, clipId: null };
  };

  const onDrop = async (e: DragEvent): Promise<void> => {
    e.preventDefault();
    clearDropPreview();
    const raw = e.dataTransfer?.getData('application/x-flickline');
    const { x, y } = local(e);
    if (!raw) {
      const files = Array.from(e.dataTransfer?.files ?? []);
      if (files.length) {
        e.stopPropagation();
        const assets = await A.importMedia(files);
        const target = dropTarget(x, y);
        let curTime = target.time;
        for (const a of assets) {
          const track: TrackTarget =
            a.kind === 'audio' ? (target.track.type === 'main' ? { type: 'auto' } : target.track) : target.track;
          await A.addMedia(a, track, curTime);
          curTime += a.kind === 'image' ? 5 * FLICKS_PER_SECOND : Math.max(a.info.duration, frameDuration(fps()));
        }
      }
      return;
    }
    e.stopPropagation();
    let item: { kind: string; id: string; ids?: string[] };
    try {
      item = JSON.parse(raw) as typeof item;
    } catch {
      return;
    }
    const target = dropTarget(x, y);
    // Audio never goes onto the main (video) track; anything else that does
    // not fit the hovered track is relocated by the model.
    const trackFor = (m: MediaAsset): TrackTarget =>
      m.kind === 'audio' && target.track.type === 'main' ? { type: 'auto' } : target.track;
    switch (item.kind) {
      case 'media': {
        let at = target.time;
        for (const id of item.ids?.length ? item.ids : [item.id]) {
          const m = project.media[id];
          if (!m) continue;
          await A.addMedia(m, trackFor(m), at);
          at += m.kind === 'image' ? 5 * FLICKS_PER_SECOND : Math.max(m.info.duration, frameDuration(fps()));
        }
        break;
      }
      case 'sfx':
        await A.addSfx(item.id, target.track.type === 'main' ? { type: 'auto' } : target.track, target.time);
        break;
      case 'effect':
        if (target.clipId) {
          select([target.clipId]);
          await A.applyEffect(item.id);
        } else await A.addEffectClip(item.id, target.time);
        break;
      case 'filter':
        if (target.clipId) {
          select([target.clipId]);
          await A.applyFilter(item.id);
        } else await A.addFilterClip(item.id, target.time);
        break;
      case 'transition':
        if (target.clipId) select([target.clipId]);
        await A.addTransition(item.id);
        break;
      case 'sticker':
        await A.addSticker(item.id, target.time);
        break;
      case 'text': {
        const preset = catalog.textPresets.find((p) => p.id === item.id);
        A.seek(target.time);
        await A.addText(preset ? preset.name : 'Default text');
        break;
      }
    }
    requestRedraw();
  };

  // ---------------------------------------------------------------- context menu

  const onContext = (e: MouseEvent): void => {
    e.preventDefault();
    const { x, y } = local(e);
    const hit = hitTest(x, y, layout(), clipsOf, ui.pxPerSec, ui.scrollX);
    if (hit.kind === 'clip' && !ui.selection.includes(hit.clipId)) select([hit.clipId]);
    const has = ui.selection.length > 0;
    const c = A.selectedClips()[0];
    const cmd = (label: string, id: string, disabled = false): MenuItem => ({
      label,
      shortcut: shortcutLabel(id),
      disabled,
      action: () => void runCommand(id),
    });
    const hasAudio = c?.kind.type === 'media' && !!project.media[c.kind.media]?.info.hasAudio;
    const items: MenuItem[] = [
      cmd('Split at playhead', 'clip.split', !has),
      cmd('Delete left of playhead', 'clip.deleteLeft', !has),
      cmd('Delete right of playhead', 'clip.deleteRight', !has),
      { separator: true },
      cmd('Copy', 'edit.copy', !has),
      cmd('Cut clip (Remove)', 'edit.cut', !has),
      cmd('Paste', 'edit.paste', ui.clipboard?.kind !== 'clips'),
      cmd('Copy attributes', 'edit.copyAttributes', !has),
      { label: 'Paste attributes', disabled: !has || ui.clipboard?.kind !== 'attributes', submenu: pasteAttrItems() },
      cmd('Delete', 'clip.delete', !has),
      { separator: true },
      ...(hasAudio && c?.kind.type === 'media'
        ? [
            {
              label: c.kind.audio.muted ? 'Unmute clip audio' : 'Mute clip audio',
              action: () => void setProp(c, 'kind.audio.muted', c.kind.type === 'media' ? !c.kind.audio.muted : true),
            },
            {
              label: 'Reset volume (0 dB)',
              action: () => void setAnim(c, 'kind.audio.volumeDb', 0),
            },
            { separator: true } as MenuItem,
          ]
        : []),
      {
        label: 'Edit',
        disabled: !has,
        submenu: [
          cmd('Split', 'clip.split'),
          cmd('Split at scene changes', 'clip.splitScenes', c?.kind.type !== 'media'),
          cmd('Remove silences', 'clip.removeSilences', c?.kind.type !== 'media'),
          cmd('Freeze frame', 'clip.freeze'),
          cmd('Reverse', 'clip.reverse'),
          cmd('Mirror', 'clip.mirror'),
          cmd('Rotate', 'clip.rotate'),
          cmd('Crop', 'clip.crop'),
        ],
      },
      {
        label: 'Export selected clips',
        disabled: !has,
        action: () => setUi({ exportSelectedOnly: true, dialog: 'export' }),
      },
      cmd('Create compound clip', 'clip.compound', !has),
      cmd('Undo compound clip', 'clip.explode', c?.kind.type !== 'compound'),
      {
        label: 'Create multicam clip',
        disabled: ui.selection.length < 2,
        submenu: [
          { label: 'Sync by audio', action: () => void A.createMulticam('audio') },
          { label: 'Sync by timeline position', action: () => void A.createMulticam('timeline') },
          { label: 'Sync by first frame', action: () => void A.createMulticam('start') },
        ],
      },
      ...(() => {
        const mc = c ? A.multicamAt(c.start) : undefined;
        if (!c || !mc || mc.clip.id !== c.id) return [];
        return [
          {
            label: 'Switch angle',
            submenu: mc.group.angles.map((ang, i) => ({
              label: `${i + 1}  ${ang.name}`,
              checked: i === mc.angle,
              action: () => void A.run({ type: 'switchAngle', clip: c.id, angle: i, at: null }),
            })),
          } as MenuItem,
        ];
      })(),
      { label: 'Save preset', disabled: !has, action: () => void savePreset() },
      cmd('Group', 'clip.group', ui.selection.length < 2),
      cmd('Ungroup', 'clip.ungroup', !project.groups.some((g) => g.clips.some((id) => ui.selection.includes(id)))),
      {
        label: 'Separate audio',
        disabled: c?.kind.type !== 'media',
        submenu: [cmd('Separate audio', 'clip.separateAudio')],
      },
      { separator: true },
      cmd(c?.enabled === false ? 'Activate clip' : 'Deactivate clip', 'clip.toggleEnabled', !has),
      { label: 'Extract audio', disabled: c?.kind.type !== 'media', action: () => void A.separateAudio() },
      { label: 'Replace clip', disabled: c?.kind.type !== 'media', action: () => void replaceClip() },
      {
        label: 'Range',
        submenu: [
          cmd('Set in point', 'play.setIn'),
          cmd('Set out point', 'play.setOut'),
          cmd('Clear range', 'play.clearRange'),
        ],
      },
    ];
    setMenu({ x: e.clientX, y: e.clientY, items });
  };

  const pasteAttrItems = (): MenuItem[] => {
    const groups = [
      'transform',
      'blend',
      'mask',
      'adjustment',
      'filter',
      'effects',
      'animation',
      'speed',
      'audio',
    ] as const;
    return [
      { label: 'All attributes', action: () => void A.pasteAttributes() },
      { separator: true },
      ...groups.map((g) => ({
        label: capitalize(g),
        action: () =>
          void A.pasteAttributes({
            transform: false,
            blend: false,
            mask: false,
            adjustment: false,
            filter: false,
            effects: false,
            animation: false,
            speed: false,
            audio: false,
            [g]: true,
          }),
      })),
    ];
  };

  const savePreset = async (): Promise<void> => {
    const c = A.selectedClips()[0];
    if (!c) return;
    const name = await askText('Save preset', `${c.name} preset`, { label: 'Preset name', ok: 'Save' });
    if (!name) return;
    const kind = c.kind.type === 'text' ? 'text' : c.kind.type === 'adjustment' ? 'adjustment' : 'clip';
    await A.run({ type: 'addPreset', preset: { id: crypto.randomUUID(), name, kind, data: c.kind } });
  };

  const replaceClip = async (): Promise<void> => {
    const c = A.selectedClips()[0];
    if (!c) return;
    const assets = await api().pickAndImport();
    const m = assets[0];
    if (m) await A.run({ type: 'replaceClipMedia', clip: c.id, media: m.id });
  };

  // ---------------------------------------------------------------- render

  const tool = (icon: IconName, label: string, id: string, disabled = false): JSX.Element => (
    <button
      class="icon-btn"
      title={`${label}${shortcutLabel(id) ? ` (${shortcutLabel(id)})` : ''}`}
      aria-label={label}
      disabled={disabled}
      onClick={() => void runCommand(id)}
    >
      <Icon name={icon} size={16} />
    </button>
  );
  const has = (): boolean => ui.selection.length > 0;
  const zoomPos = (): number => Math.log(ui.pxPerSec / 2) / Math.log(4000 / 2);

  return (
    <div class="timeline">
      <div class="tl-toolbar">
        <button
          class={`icon-btn ${ui.tool === 'select' ? '' : 'active'}`}
          title="Select / Split tool (A / B)"
          aria-label="Tool"
          onClick={() => setUi('tool', ui.tool === 'select' ? 'split' : 'select')}
        >
          <Icon name={ui.tool === 'select' ? 'MousePointer2' : 'Scissors'} size={16} />
        </button>
        <span class="sep" />
        {tool('Undo2', 'Undo', 'edit.undo', !project.undoLabel)}
        {tool('Redo2', 'Redo', 'edit.redo', !project.redoLabel)}
        <span class="sep" />
        {tool('SquareSplitHorizontal', 'Split', 'clip.split')}
        {tool('ArrowLeftToLine', 'Delete left', 'clip.deleteLeft')}
        {tool('ArrowRightToLine', 'Delete right', 'clip.deleteRight')}
        {tool('Trash2', 'Delete', 'clip.delete', !has() && !ui.selectedTransition)}
        {tool('Bookmark', 'Add marker', 'marker.add')}
        {tool('Snowflake', 'Freeze frame', 'clip.freeze')}
        {tool('Rewind', 'Reverse', 'clip.reverse', !has())}
        {tool('FlipHorizontal2', 'Mirror', 'clip.mirror', !has())}
        {tool('RotateCw', 'Rotate', 'clip.rotate', !has())}
        {tool('Crop', 'Crop', 'clip.crop', !has())}
        <div class="right">
          <button
            class="icon-btn"
            title="Record voiceover"
            aria-label="Record voiceover"
            onClick={() => window.dispatchEvent(new Event('flickline:record'))}
          >
            <Icon name="Mic" size={16} />
          </button>
          <span class="sep" />
          <button
            class={`icon-btn ${project.settings?.edit.magnet ? 'active' : ''}`}
            title={`Main track magnet (${shortcutLabel('timeline.magnet')})`}
            aria-label="Main track magnet"
            onClick={() => void A.toggleFlag('magnet')}
          >
            <Icon name="Magnet" size={16} />
          </button>
          <button
            class={`icon-btn ${ui.snapping ? 'active' : ''}`}
            title={`Auto snapping (${shortcutLabel('timeline.snap')})`}
            aria-label="Auto snapping"
            onClick={() => setUi('snapping', !ui.snapping)}
          >
            <Icon name="AlignHorizontalSpaceAround" size={16} />
          </button>
          <button
            class={`icon-btn ${project.settings?.edit.linkage ? 'active' : ''}`}
            title={`Linkage (${shortcutLabel('timeline.linkage')})`}
            aria-label="Linkage"
            onClick={() => void A.toggleFlag('linkage')}
          >
            <Icon name="Link" size={16} />
          </button>
          <button
            class={`icon-btn ${ui.previewAxis ? 'active' : ''}`}
            title={`Preview axis (${shortcutLabel('timeline.axis')})`}
            aria-label="Preview axis"
            onClick={() => setUi('previewAxis', !ui.previewAxis)}
          >
            <Icon name="SeparatorVertical" size={16} />
          </button>
          <span class="sep" />
          {tool('Maximize', 'Fit timeline', 'timeline.fit')}
          {tool('ZoomOut', 'Zoom out', 'timeline.zoomOut')}
          <input
            class="zoom"
            type="range"
            min={0}
            max={1000}
            value={Math.round(zoomPos() * 1000)}
            aria-label="Zoom"
            onInput={(e) => setUi('pxPerSec', 2 * Math.pow(4000 / 2, Number(e.currentTarget.value) / 1000))}
          />
          {tool('ZoomIn', 'Zoom in', 'timeline.zoomIn')}
        </div>
      </div>
      <div
        class="tl-body"
        ref={wrap}
        tabIndex={0}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={cancelDrag}
        onLostPointerCapture={cancelDrag}
        onPointerLeave={() => {
          skimmer = null;
          razor = null;
          if (hoveredVolClip) {
            hoveredVolClip = null;
            requestRedraw();
          } else {
            schedule();
          }
        }}
        onWheel={onWheel}
        onContextMenu={onContext}
        onDragOver={(e) => {
          e.preventDefault();
          const { x, y } = local(e);
          const tr = trackAt(layout(), y);
          dropPreview = { time: Math.max(0, xToTime(x, ui.pxPerSec, ui.scrollX)), trackY: tr ? tr.y + tr.h / 2 : y };
          window.clearTimeout(dropTimer);
          dropTimer = window.setTimeout(clearDropPreview, 300);
          schedule();
        }}
        onDragLeave={(e) => {
          // Ignore leave events fired when moving between child elements.
          const to = e.relatedTarget as Node | null;
          if (to && wrap.contains(to)) return;
          clearDropPreview();
        }}
        onDrop={(e) => void onDrop(e)}
      >
        <canvas ref={bg} />
        <canvas ref={content} />
        <canvas ref={overlay} />
        <div class="tl-headers">
          <For each={layout()}>
            {(lt) => {
              const tr = (): (typeof project.tracks)[string] | undefined => project.tracks[lt.id];
              const flags = (patch: { locked?: boolean; hidden?: boolean; muted?: boolean }): Command => ({
                type: 'setTrackFlags',
                id: lt.id,
                flags: {
                  locked: patch.locked ?? null,
                  hidden: patch.hidden ?? null,
                  muted: patch.muted ?? null,
                  name: null,
                },
              });
              const icon = (): IconName =>
                ({
                  video: 'Film',
                  audio: 'Music',
                  text: 'Type',
                  sticker: 'Sticker',
                  effect: 'Sparkles',
                  filter: 'Aperture',
                  adjustment: 'SlidersHorizontal',
                  caption: 'Captions',
                })[lt.kind] as IconName;
              return (
                <div
                  class="tl-head"
                  style={{ top: `${lt.y}px`, height: `${lt.h}px` }}
                  onPointerDown={(e) => e.stopPropagation()}
                >
                  <span class="kind" title={lt.kind}>
                    <Icon name={icon()} size={13} />
                  </span>
                  <button
                    class={`icon-btn sm ${tr()?.locked ? 'on' : ''}`}
                    aria-label="Lock track"
                    onClick={() => void A.run(flags({ locked: !tr()?.locked }))}
                  >
                    <Icon name={tr()?.locked ? 'Lock' : 'LockOpen'} size={12} />
                  </button>
                  <Show when={lt.kind !== 'audio'}>
                    <button
                      class={`icon-btn sm ${tr()?.hidden ? 'on' : ''}`}
                      aria-label="Hide track"
                      onClick={() => void A.run(flags({ hidden: !tr()?.hidden }))}
                    >
                      <Icon name={tr()?.hidden ? 'EyeOff' : 'Eye'} size={12} />
                    </button>
                  </Show>
                  <Show when={lt.kind === 'audio' || lt.kind === 'video'}>
                    <button
                      class={`icon-btn sm ${tr()?.muted ? 'on' : ''}`}
                      aria-label="Mute track"
                      onClick={() => void A.run(flags({ muted: !tr()?.muted }))}
                    >
                      <Icon name={tr()?.muted ? 'VolumeX' : 'Volume2'} size={12} />
                    </button>
                  </Show>
                  <button
                    class="icon-btn sm"
                    aria-label="Track menu"
                    onClick={(e) =>
                      setMenu({
                        x: e.clientX,
                        y: e.clientY,
                        items: [
                          {
                            label: 'Rename track',
                            action: () =>
                              void askText('Rename track', tr()?.name ?? '', { ok: 'Rename' }).then((n) => {
                                if (n !== null)
                                  void A.run({
                                    type: 'setTrackFlags',
                                    id: lt.id,
                                    flags: { locked: null, hidden: null, muted: null, name: n },
                                  });
                              }),
                          },
                          {
                            label: 'Add track above',
                            action: () =>
                              void A.run({ type: 'addTrack', kind: lt.kind, index: project.trackOrder.indexOf(lt.id) }),
                          },
                          {
                            label: 'Add track below',
                            action: () =>
                              void A.run({
                                type: 'addTrack',
                                kind: lt.kind,
                                index: project.trackOrder.indexOf(lt.id) + 1,
                              }),
                          },
                          {
                            label: 'Delete track',
                            disabled: lt.isMain,
                            action: () => void A.run({ type: 'removeTrack', id: lt.id }),
                          },
                        ],
                      })
                    }
                  >
                    <Icon name="Ellipsis" size={12} />
                  </button>
                  <Show when={lt.isMain}>
                    <button class="cover" onClick={() => setUi('dialog', 'cover')} title="Edit project cover">
                      <Icon name="Pencil" size={11} />
                      {t('cover')}
                    </button>
                  </Show>
                </div>
              );
            }}
          </For>
        </div>
        <ScrollBar
          dir="h"
          aria-label="Scroll timeline horizontally"
          length={hView()}
          view={hView()}
          content={hContent()}
          value={ui.scrollX}
          onScroll={setScrollX}
          style={{ left: `${HEADER_W}px`, bottom: '0' }}
        />
        <Show when={vScrollable()}>
          <ScrollBar
            dir="v"
            aria-label="Scroll tracks vertically"
            length={Math.max(1, trackAreaH() - RULER_H)}
            view={trackAreaH() - RULER_H}
            content={contentH() + 20}
            value={ui.scrollY}
            onScroll={setScrollY}
            style={{ right: '0', top: `${RULER_H}px` }}
          />
        </Show>
        <Show when={ui.debugOverlay}>
          <div class="tl-debug mono">
            timeline frame {frameMs().toFixed(2)} ms · {Object.keys(project.clips).length} clips
          </div>
        </Show>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}

declare const __FLICKLINE_MOCK__: boolean;

/** Per-layer paint times of the last frame (bench hook). */
const lastBreakdown = { bg: 0, content: 0, overlay: 0 };

/** Timeline frame-time statistics (PLAN §21.3). */
export interface TimelineBenchResult {
  frames: number;
  p50: number;
  p95: number;
  max: number;
  mean: number;
  over8ms: number;
  clips: number;
  meanLayers: { bg: number; content: number; overlay: number };
}

/**
 * Debug hook for the headless performance harness (scripts/bench-timeline.py):
 * scrolls and zooms the timeline for `frames` animation frames, timing every
 * full repaint (background + clips + overlay). Mock/dev builds only.
 */
function installBenchHook(repaint: () => number): void {
  if (!__FLICKLINE_MOCK__ && !import.meta.env.DEV) return;
  const w = window as unknown as { __flicklineBench?: Record<string, unknown> };
  w.__flicklineBench = {
    ...w.__flicklineBench,
    timeline: (frames = 600): Promise<TimelineBenchResult> =>
      new Promise((resolve) => {
        const samples: number[] = [];
        const layers = { bg: 0, content: 0, overlay: 0 };
        const z0 = ui.pxPerSec;
        let i = 0;
        const step = (): void => {
          // Alternate horizontal scrolling and zooming like a user would.
          const phase = Math.floor(i / 150) % 2;
          if (phase === 0) setUi('scrollX', (i % 150) * 40);
          else setUi('pxPerSec', z0 * (1 + 0.5 * Math.sin(i / 10)));
          samples.push(repaint());
          layers.bg += lastBreakdown.bg;
          layers.content += lastBreakdown.content;
          layers.overlay += lastBreakdown.overlay;
          if (++i < frames) requestAnimationFrame(step);
          else {
            setUi({ pxPerSec: z0, scrollX: 0 });
            const sorted = [...samples].sort((a, b) => a - b);
            const q = (p: number): number => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? 0;
            resolve({
              frames,
              p50: q(0.5),
              p95: q(0.95),
              max: sorted[sorted.length - 1] ?? 0,
              mean: samples.reduce((a, b) => a + b, 0) / samples.length,
              over8ms: samples.filter((x) => x > 8).length,
              clips: Object.keys(project.clips).length,
              meanLayers: {
                bg: layers.bg / frames,
                content: layers.content / frames,
                overlay: layers.overlay / frames,
              },
            });
          }
        };
        requestAnimationFrame(step);
      }),
  };
}
