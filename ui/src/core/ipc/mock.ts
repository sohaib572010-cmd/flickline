// Browser mock backend: the real Rust model (cl-wasm) + browser media
// elements + localStorage persistence. Lets the full UI run in a plain browser
// (`pnpm dev:mock`) and in tests.
//
// Methods are `async` to satisfy the asynchronous `Backend` contract (the Tauri
// backend really awaits IPC); most mock implementations complete synchronously.
/* eslint-disable @typescript-eslint/require-await */
import init, { WasmEditor, initSync } from '../wasm/cl_wasm.js';
import type {
  AutosaveStatus,
  Backend,
  BeatResult,
  FontInfo,
  ClockSync,
  CustomAsset,
  Filmstrip,
  FrameSource,
  MeterLevels,
  PlaybackStatsSnapshot,
  PreviewFrame,
  Quality,
  RelinkCandidate,
  UpdateInfo,
  UpdateInstallKind,
  WindowControls,
  MulticamRequest,
  SmartEdit,
} from './backend';
import type {
  AppSettings,
  ApplyResult,
  Command,
  TrackTarget,
  ExportResult,
  ExportSettings,
  FrameEval,
  MediaAsset,
  MediaKind,
  Progress,
  Project,
  ProjectMeta,
  TextStyle,
  TimeRange,
} from './model';
import { MockCompositor } from './mockRender';
import { FLICKS_PER_SECOND, secondsToFlicks } from '../time';
import { uuidv7 } from '../util';

const LS_KEY = 'flickline.mock.projects';

interface Stored {
  meta: ProjectMeta;
  project: Project;
}

function loadAll(): Record<string, Stored> {
  try {
    const raw = localStorage.getItem(LS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, Stored>) : {};
  } catch {
    return {};
  }
}

function saveAll(all: Record<string, Stored>): void {
  try {
    localStorage.setItem(LS_KEY, JSON.stringify(all));
  } catch {
    /* storage unavailable or full: persistence is best-effort in mock mode */
  }
}

const DEFAULT_SETTINGS: AppSettings = {
  general: { projectsRoot: null, autosaveSeconds: 2, language: 'en', checkUpdates: true },
  performance: {
    gpuAdapter: 'auto',
    hwDecode: true,
    hwEncode: true,
    previewQuality: 'full',
    proxyThresholdHeight: 2160,
    cacheDir: null,
    cacheLimitMb: 10240,
    gpuCacheMb: 1024,
    cpuCacheMb: 1536,
    compatibilityRendering: false,
  },
  audio: { outputDevice: null, inputDevice: null, scrubAudio: true },
  editing: { imageDurationMs: 5000, transitionDurationMs: 500, snapThresholdPx: 8 },
};

// Typed views of the JSON documents produced by the WASM editor.
const parseProject = (s: string): Project => JSON.parse(s) as Project;
const parseApply = (s: string): ApplyResult => JSON.parse(s) as ApplyResult;
const parseEval = (s: string): FrameEval => JSON.parse(s) as FrameEval;

export class MockBackend implements Backend {
  readonly kind = 'mock' as const;

  readonly window: WindowControls = {
    minimize: () => undefined,
    toggleMaximize: () => {
      if (document.fullscreenElement) void document.exitFullscreen();
      else void document.documentElement.requestFullscreen().catch(() => undefined);
    },
    close: () => window.close(),
  };

  onFileDrop(): () => void {
    return () => undefined;
  }
  private ed: WasmEditor | null = null;
  private projectId: string | null = null;
  private elements = new Map<string, HTMLVideoElement | HTMLImageElement>();
  private compositor: MockCompositor | null = null;
  private frameSubs = new Set<(f: PreviewFrame) => void>();
  private clockSubs = new Set<(c: ClockSync) => void>();
  private autosaveSubs = new Set<(s: AutosaveStatus) => void>();
  private patchSubs = new Set<(r: ApplyResult) => void>();
  private errorSubs = new Set<(msg: string) => void>();
  private width = 640;
  private height = 360;
  private playing = false;
  private rate = 1;
  private position = 0;
  private playStart = 0;
  private playOrigin = 0;
  private raf = 0;
  private seq = 0;
  private loop: TimeRange | null = null;
  private settings: AppSettings = DEFAULT_SETTINGS;
  private keymap: Record<string, string[]> = {};
  private saveTimer = 0;
  private exportCancelToken: { cancelled: boolean } | null = null;
  private exportActive: Promise<void> | null = null;

  static async create(wasm?: BufferSource): Promise<MockBackend> {
    if (wasm) initSync({ module: wasm });
    else await init();
    return new MockBackend();
  }

  private editor(): WasmEditor {
    if (!this.ed) throw new Error('no project open');
    return this.ed;
  }

  async listProjects(): Promise<ProjectMeta[]> {
    return Object.values(loadAll())
      .map((s) => s.meta)
      .sort((a, b) => b.modifiedMs - a.modifiedMs);
  }

  private captureCover(p: Project): string | null {
    if (!this.compositor || !this.ed) return null;
    const clips = p.timeline.tracks.flatMap((t) => t.clips);
    if (!clips.length) return null;
    try {
      const first = clips.reduce((a, b) => (a.start <= b.start ? a : b));
      const t = first.start + Math.min(first.duration / 2, FLICKS_PER_SECOND);
      const ev = this.evalSync(t);
      if (!ev) return null;
      const canvas = this.compositor.render(ev, 320, 180);
      if (canvas instanceof HTMLCanvasElement) return canvas.toDataURL('image/jpeg', 0.8);
    } catch {
      /* jsdom or tainted canvas */
    }
    return null;
  }

  private meta(p: Project, created?: number, cover?: string | null): ProjectMeta {
    const now = Date.now();
    const clips = p.timeline.tracks.reduce((n, t) => n + t.clips.length, 0);
    const end = Math.max(0, ...p.timeline.tracks.flatMap((t) => t.clips.map((c) => c.start + c.duration)));
    return {
      id: p.id,
      name: p.name,
      createdMs: created ?? now,
      modifiedMs: now,
      duration: end,
      clipCount: clips,
      cover: cover ?? null,
    };
  }

  async createProject(name: string): Promise<Project> {
    const ed = WasmEditor.newProject(name);
    const p = parseProject(ed.snapshot());
    const all = loadAll();
    all[p.id] = { meta: this.meta(p), project: p };
    saveAll(all);
    return p;
  }

  async openProject(id: string): Promise<Project> {
    const s = loadAll()[id];
    if (!s) throw new Error(`project ${id} not found`);
    this.ed?.free();
    this.ed = WasmEditor.fromJson(JSON.stringify(s.project));
    this.projectId = id;
    this.compositor = new MockCompositor({ get: (m) => this.elements.get(m) });
    // Re-create media elements for object URLs that survived (same session only).
    for (const a of Object.values(s.project.media)) this.ensureElement(a);
    return parseProject(this.ed.snapshot());
  }

  async closeProject(): Promise<void> {
    await this.saveProject();
    this.pause();
    this.ed?.free();
    this.ed = null;
    this.projectId = null;
  }

  async saveProject(): Promise<void> {
    if (!this.ed || !this.projectId) return;
    const p = parseProject(this.ed.snapshot());
    const all = loadAll();
    const cover = this.captureCover(p) ?? all[p.id]?.meta.cover ?? null;
    all[p.id] = { meta: this.meta(p, all[p.id]?.meta.createdMs, cover), project: p };
    saveAll(all);
    for (const cb of this.autosaveSubs) cb({ state: 'saved', at: Date.now() });
  }

  private scheduleSave(): void {
    window.clearTimeout(this.saveTimer);
    for (const cb of this.autosaveSubs) cb({ state: 'saving', at: Date.now() });
    this.saveTimer = window.setTimeout(() => void this.saveProject(), 1500);
  }

  async renameProject(id: string, name: string): Promise<void> {
    const all = loadAll();
    const s = all[id];
    if (!s) return;
    s.project.name = name;
    s.meta.name = name;
    saveAll(all);
    if (this.projectId === id) await this.apply({ type: 'renameProject', name });
  }

  async duplicateProject(id: string): Promise<void> {
    const all = loadAll();
    const s = all[id];
    if (!s) return;
    const nid = uuidv7();
    const project = { ...s.project, id: nid, name: `${s.project.name} copy` };
    all[nid] = { meta: { ...this.meta(project), name: project.name }, project };
    saveAll(all);
  }

  async deleteProject(id: string): Promise<void> {
    const all = loadAll();
    delete all[id];
    saveAll(all);
  }

  private result(json: string): ApplyResult {
    const r = parseApply(json);
    this.scheduleSave();
    this.redraw();
    return r;
  }

  async apply(cmd: Command): Promise<ApplyResult> {
    return this.result(this.editor().apply(JSON.stringify(cmd)));
  }
  async beginTransaction(label: string): Promise<void> {
    this.editor().beginTransaction(label);
  }
  async commitTransaction(): Promise<ApplyResult> {
    return this.result(this.editor().commitTransaction());
  }
  async rollbackTransaction(): Promise<ApplyResult> {
    return this.result(this.editor().rollbackTransaction());
  }
  async undo(): Promise<ApplyResult> {
    return this.result(this.editor().undo());
  }
  async redo(): Promise<ApplyResult> {
    return this.result(this.editor().redo());
  }
  async snapshot(): Promise<Project> {
    return parseProject(this.editor().snapshot());
  }

  private ensureElement(a: MediaAsset): void {
    if (this.elements.has(a.id) || !a.path.startsWith('blob:')) return;
    if (a.kind === 'video' || a.kind === 'audio') {
      const v = document.createElement('video');
      v.src = a.path;
      v.muted = true;
      v.preload = 'auto';
      v.crossOrigin = 'anonymous';
      v.addEventListener('seeked', () => this.redraw());
      this.elements.set(a.id, v);
    } else {
      const img = new Image();
      img.src = a.path;
      img.onload = () => this.redraw();
      this.elements.set(a.id, img);
    }
  }

  private probeFile(file: File): Promise<MediaAsset> {
    const url = URL.createObjectURL(file);
    const kindOf = (): MediaKind => {
      if (file.type.startsWith('audio/')) return 'audio';
      if (file.type === 'image/gif') return 'animatedImage';
      if (file.type.startsWith('image/')) return 'image';
      return 'video';
    };
    const kind = kindOf();
    const base = (info: Partial<MediaAsset['info']>): MediaAsset => ({
      id: uuidv7(),
      name: file.name,
      path: url,
      relPath: null,
      kind,
      contentHash: `${file.name}:${file.size}:${file.lastModified}`,
      status: 'ok',
      proxy: { path: null, progress: null },
      info: {
        duration: 0,
        container: file.type,
        fileSize: file.size,
        hasVideo: kind !== 'audio',
        width: 0,
        height: 0,
        fps: { num: 30, den: 1 },
        vfr: false,
        rotation: 0,
        videoCodec: null,
        pixFmt: null,
        bitDepth: 8,
        color: { matrix: 'Bt709', range: 'Limited', transfer: 'Bt709' },
        hasAudio: kind === 'video' || kind === 'audio',
        audioCodec: null,
        sampleRate: 48000,
        channels: 2,
        frames: null,
        ...info,
      },
    });
    return new Promise((resolve) => {
      if (kind === 'image' || kind === 'animatedImage') {
        const img = new Image();
        img.onload = () => resolve(base({ width: img.naturalWidth, height: img.naturalHeight, hasAudio: false }));
        img.onerror = () => resolve(base({ width: 1280, height: 720 }));
        img.src = url;
        return;
      }
      const v = document.createElement('video');
      v.preload = 'metadata';
      v.onloadedmetadata = () =>
        resolve(
          base({
            duration: secondsToFlicks(Number.isFinite(v.duration) ? v.duration : 5),
            width: v.videoWidth,
            height: v.videoHeight,
            hasVideo: v.videoWidth > 0,
          }),
        );
      v.onerror = () => resolve(base({ duration: secondsToFlicks(5), width: 1280, height: 720 }));
      v.src = url;
    });
  }

  async pickAndImport(): Promise<MediaAsset[]> {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = true;
    input.accept = 'video/*,audio/*,image/*';
    const files = await new Promise<File[]>((resolve) => {
      input.onchange = () => resolve(Array.from(input.files ?? []));
      input.click();
    });
    return this.importFiles(files);
  }

  async importFiles(files: File[] | string[]): Promise<MediaAsset[]> {
    const real = files.filter((f): f is File => typeof f !== 'string');
    const assets = await Promise.all(real.map((f) => this.probeFile(f)));
    if (assets.length) {
      const r = await this.apply({ type: 'importMedia', assets });
      for (const cb of this.patchSubs) cb(r);
    }
    for (const a of assets) this.ensureElement(a);
    return assets;
  }

  posterUrl(media: MediaAsset): string | null {
    return media.kind === 'image' || media.kind === 'animatedImage' ? media.path : null;
  }
  fxThumbUrl(): string | null {
    return null;
  }

  projectCoverUrl(meta: ProjectMeta): string | null {
    return meta.cover;
  }

  async filmstrip(media: MediaAsset): Promise<Filmstrip | null> {
    if (media.kind === 'image' || media.kind === 'animatedImage') {
      const el = this.elements.get(media.id);
      if (!(el instanceof HTMLImageElement)) return null;
      if (!el.complete) {
        await new Promise((r) => {
          el.addEventListener('load', r, { once: true });
          el.addEventListener('error', r, { once: true });
        });
      }
      if (!el.naturalWidth) return null;
      const h = 64;
      const w = Math.max(16, Math.round((h * el.naturalWidth) / el.naturalHeight));
      const sheet = document.createElement('canvas');
      sheet.width = w;
      sheet.height = h;
      const ctx = sheet.getContext('2d');
      if (!ctx) return null;
      ctx.drawImage(el, 0, 0, w, h);
      return { level: 3600, thumbWidth: w, thumbHeight: h, perSheet: 1, sheets: [sheet.toDataURL('image/jpeg', 0.85)] };
    }
    if (media.kind !== 'video') return null;
    const el = this.elements.get(media.id);
    if (!(el instanceof HTMLVideoElement)) return null;
    // Capture a handful of frames into one sprite sheet.
    const n = 12;
    const h = 64;
    const w = Math.max(16, Math.round((h * (media.info.width || 16)) / (media.info.height || 9)));
    const sheet = document.createElement('canvas');
    sheet.width = w * n;
    sheet.height = h;
    const ctx = sheet.getContext('2d');
    if (!ctx) return null;
    const v = document.createElement('video');
    v.src = media.path;
    v.muted = true;
    await new Promise((r) => (v.onloadeddata = r));
    const dur = media.info.duration / FLICKS_PER_SECOND;
    for (let i = 0; i < n; i++) {
      v.currentTime = (dur * (i + 0.5)) / n;
      await new Promise((r) => (v.onseeked = r));
      ctx.drawImage(v, i * w, 0, w, h);
    }
    return { level: dur / n, thumbWidth: w, thumbHeight: h, perSheet: n, sheets: [sheet.toDataURL('image/jpeg', 0.7)] };
  }

  async waveform(media: MediaAsset): Promise<Int8Array | null> {
    if (!media.info.hasAudio) return null;
    try {
      const buf = await (await fetch(media.path)).arrayBuffer();
      const ac = new OfflineAudioContext(1, 1, 48000);
      const audio = await ac.decodeAudioData(buf);
      const ch = audio.getChannelData(0);
      const block = Math.max(1, Math.round(audio.sampleRate / 187.5));
      const out = new Int8Array(Math.ceil(ch.length / block) * 2);
      for (let i = 0, o = 0; i < ch.length; i += block, o += 2) {
        let mn = 1;
        let mx = -1;
        for (let j = i; j < Math.min(ch.length, i + block); j++) {
          const s = ch[j] ?? 0;
          if (s < mn) mn = s;
          if (s > mx) mx = s;
        }
        out[o] = Math.round(mn * 127);
        out[o + 1] = Math.round(mx * 127);
      }
      return out;
    } catch {
      return null;
    }
  }

  async evaluate(t: number): Promise<FrameEval> {
    return parseEval(this.editor().evaluate(t));
  }

  private evalSync(t: number): FrameEval | null {
    if (!this.ed) return null;
    return parseEval(this.ed.evaluate(t));
  }

  private redraw(): void {
    if (this.playing || !this.ed || !this.compositor) return;
    this.emitFrame(this.position);
  }

  private emitFrame(t: number): void {
    const f = this.evalSync(t);
    if (!f || !this.compositor) return;
    const canvas = this.compositor.render(f, this.width, this.height);
    this.seq += 1;
    for (const cb of this.frameSubs) cb({ kind: 'canvas', seq: this.seq, pts: t, canvas });
  }

  previewConfigure(width: number, height: number, quality: Quality): void {
    const k = quality === 'half' ? 0.5 : quality === 'quarter' ? 0.25 : 1;
    this.width = Math.max(16, Math.round(width * k));
    this.height = Math.max(16, Math.round(height * k));
    this.redraw();
  }

  seek(t: number, _scrub: boolean): void {
    this.position = Math.max(0, t);
    if (this.playing) {
      this.playOrigin = this.position;
      this.playStart = performance.now();
    }
    this.redraw();
    this.emitClock();
  }

  private duration(): number {
    const p = this.ed ? parseProject(this.ed.snapshot()) : null;
    return p ? Math.max(0, ...p.timeline.tracks.flatMap((tr) => tr.clips.map((c) => c.start + c.duration))) : 0;
  }

  play(rate: number): void {
    this.rate = rate;
    this.playing = true;
    this.playOrigin = this.position;
    this.playStart = performance.now();
    const end = this.loop ? this.loop.start + this.loop.duration : this.duration();
    const tick = (): void => {
      if (!this.playing) return;
      const t = this.playOrigin + ((performance.now() - this.playStart) / 1000) * this.rate * FLICKS_PER_SECOND;
      if (t >= end || t < 0) {
        if (this.loop) {
          this.playOrigin = this.loop.start;
          this.playStart = performance.now();
        } else {
          this.position = Math.max(0, Math.min(end, t));
          this.pause();
          return;
        }
      }
      this.position = t;
      this.emitFrame(t);
      this.raf = requestAnimationFrame(tick);
    };
    this.emitClock();
    this.raf = requestAnimationFrame(tick);
  }

  pause(at?: number): void {
    if (this.playing && at !== undefined && Math.abs(at - this.position) < FLICKS_PER_SECOND / 4) this.position = at;
    this.playing = false;
    cancelAnimationFrame(this.raf);
    this.emitClock();
    this.redraw();
  }

  setLoop(range: TimeRange | null): void {
    this.loop = range;
  }

  private emitClock(): void {
    const c: ClockSync = { time: this.position, at: performance.now(), rate: this.rate, playing: this.playing };
    for (const cb of this.clockSubs) cb(c);
  }

  readonly frames: FrameSource = {
    subscribe: (cb) => {
      this.frameSubs.add(cb);
      this.redraw();
      return () => this.frameSubs.delete(cb);
    },
  };

  onClock(cb: (c: ClockSync) => void): () => void {
    this.clockSubs.add(cb);
    return () => this.clockSubs.delete(cb);
  }

  onAutosave(cb: (s: AutosaveStatus) => void): () => void {
    this.autosaveSubs.add(cb);
    return () => this.autosaveSubs.delete(cb);
  }
  onProjectPatch(cb: (r: ApplyResult) => void): () => void {
    this.patchSubs.add(cb);
    return () => this.patchSubs.delete(cb);
  }
  onErrorToast(cb: (msg: string) => void): () => void {
    this.errorSubs.add(cb);
    return () => this.errorSubs.delete(cb);
  }
  onReturnHome(_cb: () => void): () => void {
    return () => undefined;
  }
  async listFonts(): Promise<string[]> {
    return [
      'Sans',
      'Serif',
      'Monospace',
      'Adwaita Sans',
      'Cantarell',
      'Comfortaa',
      'Droid Arabic Kufi',
      'Droid Sans',
      'Inter',
      'JetBrains Mono',
      'Liberation Mono',
      'Liberation Sans',
      'Liberation Serif',
      'Montserrat',
      'Noto Sans',
      'Noto Serif',
      'Roboto',
      'Ubuntu',
    ];
  }
  async fontCatalog(): Promise<FontInfo[]> {
    const ar = new Set([
      'Droid Arabic Kufi',
      'Noto Sans',
      'Noto Sans Arabic',
      'Vazirmatn',
      'Amiri',
      'Cairo',
      'Tajawal',
    ]);
    const mono = new Set(['Monospace', 'JetBrains Mono', 'Liberation Mono']);
    const names = [...(await this.listFonts()), 'Noto Sans Arabic', 'Vazirmatn', 'Amiri', 'Cairo', 'Tajawal'];
    return [...new Set(names)].sort().map((family) => ({
      family,
      scripts: ar.has(family) ? (family === 'Noto Sans' ? ['latin'] : ['arabic', 'latin']) : ['latin'],
      monospace: mono.has(family),
      userFile: null,
      faces: 1,
    }));
  }
  async importFonts(): Promise<string[]> {
    return [];
  }
  async reloadFonts(): Promise<number> {
    return (await this.fontCatalog()).length;
  }
  fontUrl(_userFile: string): string | null {
    return null;
  }
  sfxUrl(_file: string): string | null {
    return null;
  }
  async measureText(
    _content: string,
    _style: TextStyle,
    _canvasW: number,
    _canvasH: number,
  ): Promise<[number, number] | null> {
    return null;
  }

  async getSettings(): Promise<AppSettings> {
    return this.settings;
  }
  async setSettings(s: AppSettings): Promise<void> {
    this.settings = s;
  }
  async getKeymap(): Promise<Record<string, string[]>> {
    return this.keymap;
  }
  async setKeymap(k: Record<string, string[]>): Promise<void> {
    this.keymap = k;
  }

  async estimateExport(s: ExportSettings): Promise<number> {
    const secs = this.duration() / FLICKS_PER_SECOND;
    const kbps = (s.video ? 10_000 : 0) + (s.audio ? s.audio.bitrateKbps : 0);
    return (kbps * 1000 * secs) / 8;
  }

  async startExport(s: ExportSettings, onProgress: (p: Progress) => void): Promise<ExportResult> {
    if (this.exportActive && this.exportCancelToken?.cancelled) {
      await this.exportActive;
    }
    const token = { cancelled: false };
    this.exportCancelToken = token;
    const run = async (): Promise<ExportResult> => {
      const total = 50;
      for (let i = 1; i <= total; i++) {
        if (token.cancelled) throw new Error('export cancelled');
        await new Promise((r) => setTimeout(r, 40));
        if (token.cancelled) throw new Error('export cancelled');
        onProgress({
          percent: (i / total) * 100,
          fps: 60,
          etaSecs: (total - i) * 0.04,
          frame: i,
          total,
          stage: 'video',
        });
      }
      return { path: `${s.folder}/${s.name}.mp4`, frames: total, seconds: 2, encoder: 'mock', realtimeFactor: 1 };
    };
    const p = run();
    this.exportActive = p.then(
      () => undefined,
      () => undefined,
    );
    try {
      return await p;
    } finally {
      if (this.exportCancelToken === token) {
        this.exportCancelToken = null;
        this.exportActive = null;
      }
    }
  }

  async cancelExport(): Promise<void> {
    if (this.exportCancelToken) this.exportCancelToken.cancelled = true;
    await this.exportActive;
  }

  async exportFrame(t: number): Promise<string> {
    const f = this.evalSync(t);
    if (!f || !this.compositor) return '';
    return this.compositor.render(f, f.width, f.height).toDataURL('image/png');
  }

  private customLuts: CustomAsset[] = [];
  private customStickers: CustomAsset[] = [];
  private meterSubs = new Set<(m: MeterLevels) => void>();
  private recordingStart = 0;
  private recordingTimer = 0;

  async exportCaptions(_trackId: string | null, format: 'srt' | 'vtt' | 'lrc', path?: string): Promise<string> {
    return path ?? `captions.${format}`;
  }
  async playbackStats(): Promise<PlaybackStatsSnapshot | null> {
    return { rendered: this.seq, dropped: 0, lastRenderUs: 1200, audioUnderruns: 0 };
  }
  onMeters(cb: (m: MeterLevels) => void): () => void {
    this.meterSubs.add(cb);
    return () => this.meterSubs.delete(cb);
  }
  async sourcePreview(_mediaId: string | null): Promise<void> {
    this.redraw();
  }
  generateProxy(_mediaId: string): void {}
  analyzeMotion(_mediaId: string): void {}
  /** Mock: timeline/start sync only (audio analysis needs the native backend). */
  async createMulticam(req: MulticamRequest): Promise<ApplyResult> {
    const p = parseProject(this.editor().snapshot());
    const clips = p.timeline.tracks.flatMap((t) => t.clips.map((c) => ({ c, t })));
    const angles: { media: string; at: number | null; clip: string | null; track: string | null; main: boolean }[] = [];
    for (const id of req.clips) {
      const hit = clips.find((x) => x.c.id === id);
      if (!hit || hit.c.kind.type !== 'media' || hit.c.kind.audioOnly) continue;
      angles.push({
        media: hit.c.kind.media,
        at: hit.c.start - hit.c.kind.sourceIn,
        clip: id,
        track: hit.t.id,
        main: hit.t.isMain,
      });
    }
    for (const m of req.media)
      if (!angles.some((a) => a.media === m)) angles.push({ media: m, at: null, clip: null, track: null, main: false });
    if (angles.length < 2) throw new Error('select at least two video clips');
    const base = Math.min(...angles.map((a) => a.at ?? Infinity).filter(Number.isFinite), 0);
    const group = {
      id: crypto.randomUUID(),
      name: req.name ?? 'Multicam',
      angles: angles.map((a) => ({
        media: a.media,
        name: p.media[a.media]?.name ?? 'Angle',
        offset: req.sync === 'timeline' ? (a.at ?? base) - base : 0,
      })),
    };
    const first = angles.find((a) => a.clip);
    const track: TrackTarget = first?.main
      ? { type: 'main' }
      : first?.track
        ? { type: 'existing', id: first.track }
        : { type: 'auto' };
    const audioAngle = req.audioAngle ?? angles.findIndex((a) => p.media[a.media]?.info.hasAudio);
    const cmd: Command = {
      type: 'createMulticam',
      group,
      at: req.sync === 'timeline' ? Math.max(0, base) : (clips.find((x) => x.c.id === first?.clip)?.c.start ?? 0),
      track,
      audio_angle: audioAngle >= 0 ? audioAngle : null,
      replace: angles.flatMap((a) => (a.clip ? [a.clip] : [])),
    };
    return this.apply(cmd);
  }
  setMulticamView(_on: boolean): void {}
  splitAtScenes(): Promise<SmartEdit> {
    return Promise.reject(new Error('Scene detection needs the desktop app'));
  }
  removeSilences(): Promise<SmartEdit> {
    return Promise.reject(new Error('Silence detection needs the desktop app'));
  }
  onJobProgress(): () => void {
    return () => undefined;
  }
  cancelJob(_jobId: string): void {}
  async listAudioDevices(): Promise<string[]> {
    return ['System Default'];
  }
  async listInputDevices(): Promise<string[]> {
    return ['System Default Microphone'];
  }
  async setAudioDevice(name: string | null): Promise<void> {
    this.settings = { ...this.settings, audio: { ...this.settings.audio, outputDevice: name } };
  }
  async measureLoudness(clipId: string): Promise<number> {
    const lufs = -16.5;
    await this.apply({ type: 'setClipProps', id: clipId, patch: { kind: { audio: { measuredLufs: lufs } } } });
    return lufs;
  }
  async detectBeats(clipId: string, sensitivity: number): Promise<BeatResult> {
    const p = this.ed ? parseProject(this.ed.snapshot()) : null;
    const clip = p?.timeline.tracks.flatMap((tr) => tr.clips).find((c) => c.id === clipId);
    const dur = clip?.duration ?? 5 * FLICKS_PER_SECOND;
    const step = Math.round((0.5 / Math.max(0.25, sensitivity + 0.5)) * FLICKS_PER_SECOND);
    const onsets: number[] = [];
    for (let t = step; t < dur; t += step) onsets.push(t);
    await this.apply({ type: 'setClipProps', id: clipId, patch: { kind: { audio: { beats: onsets } } } });
    return { onsets, bpm: 120 };
  }
  async startRecording(): Promise<void> {
    this.recordingStart = performance.now();
    window.clearInterval(this.recordingTimer);
    this.recordingTimer = window.setInterval(() => {
      const v = 0.25 + 0.35 * Math.abs(Math.sin(performance.now() / 180));
      for (const cb of this.meterSubs) cb({ peakL: v, peakR: v, rmsL: v * 0.7, rmsR: v * 0.7 });
    }, 50);
  }
  async stopRecording(at: number): Promise<string | null> {
    window.clearInterval(this.recordingTimer);
    for (const cb of this.meterSubs) cb({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
    const secs = Math.max(1, (performance.now() - this.recordingStart) / 1000);
    const dur = secondsToFlicks(secs);
    const mediaId = uuidv7();
    const asset: MediaAsset = {
      id: mediaId,
      name: `voiceover_${Date.now()}.wav`,
      path: 'mock://voiceover.wav',
      relPath: null,
      kind: 'audio',
      contentHash: mediaId,
      status: 'ok',
      proxy: { path: null, progress: null },
      info: {
        duration: dur,
        container: 'wav',
        fileSize: Math.round(secs * 192000),
        hasVideo: false,
        width: 0,
        height: 0,
        fps: null,
        vfr: false,
        rotation: 0,
        videoCodec: null,
        pixFmt: null,
        bitDepth: 8,
        color: { matrix: 'Bt709', range: 'Limited', transfer: 'Bt709' },
        hasAudio: true,
        audioCodec: 'pcm_s16le',
        sampleRate: 48000,
        channels: 2,
        frames: null,
      },
    };
    await this.apply({ type: 'importMedia', assets: [asset] });
    const clipId = uuidv7();
    const z = { base: 0 };
    const hsl = { hue: 0, saturation: 0, lightness: 0 };
    const wh = { x: 0, y: 0, luma: 0 };
    await this.apply({
      type: 'insertClips',
      at: Math.max(0, Math.round(at)),
      track: { type: 'auto' },
      clips: [
        {
          id: clipId,
          name: asset.name,
          start: Math.max(0, Math.round(at)),
          duration: dur,
          enabled: true,
          transitionOut: null,
          link: null,
          attachedTo: null,
          kind: {
            type: 'media',
            media: mediaId,
            sourceIn: 0,
            audioOnly: true,
            speed: { type: 'constant', rate: 1, preservePitch: true },
            frameBlend: false,
            reversed: false,
            freeze: null,
            visual: {
              position: { base: { x: 0, y: 0 } },
              scale: { base: { x: 1, y: 1 } },
              uniformScale: true,
              rotation: z,
              opacity: { base: 1 },
              blendMode: 'normal',
              crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
              flipH: false,
              flipV: false,
              rotate90: 0,
            },
            audio: {
              volumeDb: z,
              pan: z,
              muted: false,
              fadeIn: 0,
              fadeOut: 0,
              normalize: null,
              measuredLufs: null,
              voiceFx: null,
              beats: [],
            },
            effects: [],
            filter: null,
            adjustment: {
              lut: null,
              temperature: z,
              tint: z,
              saturation: z,
              exposure: z,
              contrast: z,
              highlights: z,
              shadows: z,
              whites: z,
              blacks: z,
              brilliance: z,
              sharpen: z,
              clarity: z,
              vignette: z,
              fade: z,
              grain: z,
              hsl: [hsl, hsl, hsl, hsl, hsl, hsl, hsl, hsl],
              curves: { luma: [], r: [], g: [], b: [] },
              wheels: { lift: wh, gamma: wh, gain: wh, offset: wh },
            },
            mask: null,
            chromaKey: null,
            animation: { in: null, out: null, combo: null, loop: null },
          },
        },
      ],
    });
    return clipId;
  }
  async relinkMedia(id: string, path: string): Promise<MediaAsset> {
    const p = this.ed ? parseProject(this.ed.snapshot()) : null;
    const cur = p?.media[id];
    if (!cur) throw new Error('media not found');
    const updated: MediaAsset = { ...cur, path, status: 'ok' };
    await this.apply({ type: 'updateMedia', asset: updated });
    return updated;
  }
  async findRelinkCandidates(_folder: string): Promise<RelinkCandidate[]> {
    return [];
  }
  async extractAudio(mediaId: string): Promise<MediaAsset> {
    const p = this.ed ? parseProject(this.ed.snapshot()) : null;
    const src = p?.media[mediaId];
    if (!src) throw new Error('media not found');
    const asset: MediaAsset = {
      ...src,
      id: uuidv7(),
      name: `${src.name.replace(/\.[^.]+$/, '')}.wav`,
      kind: 'audio',
      info: { ...src.info, hasVideo: false, hasAudio: true },
    };
    await this.apply({ type: 'importMedia', assets: [asset] });
    return asset;
  }
  async importLut(): Promise<CustomAsset | null> {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.cube';
    const file = await new Promise<File | null>((resolve) => {
      input.onchange = () => resolve(input.files?.[0] ?? null);
      input.click();
    });
    if (!file) return null;
    const name = file.name.replace(/\.cube$/i, '');
    const asset: CustomAsset = { id: `custom:${name}`, name, category: 'Imported', path: file.name };
    this.customLuts = [...this.customLuts.filter((x) => x.id !== asset.id), asset];
    return asset;
  }
  async listCustomLuts(): Promise<CustomAsset[]> {
    return this.customLuts;
  }
  async importStickers(): Promise<CustomAsset[]> {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = true;
    input.accept = 'image/*';
    const files = await new Promise<File[]>((resolve) => {
      input.onchange = () => resolve(Array.from(input.files ?? []));
      input.click();
    });
    const added = files.map((f) => ({
      id: `sticker:${f.name}`,
      name: f.name.replace(/\.[^.]+$/, ''),
      category: 'Imported',
      path: URL.createObjectURL(f),
    }));
    this.customStickers = [...this.customStickers, ...added];
    return added;
  }
  async listCustomStickers(): Promise<CustomAsset[]> {
    return this.customStickers;
  }
  async cacheSizeBytes(): Promise<number> {
    return 0;
  }
  async clearCache(): Promise<number> {
    return 0;
  }
  async setCover(frameTime: number | null, _imagePath: string | null): Promise<string> {
    const p = this.ed ? parseProject(this.ed.snapshot()) : null;
    if (p && frameTime !== null) {
      await this.apply({
        type: 'setProjectSettings',
        settings: { ...p.settings, cover: { type: 'frame', time: Math.round(frameTime) } },
      });
    }
    return '';
  }
  async pickFolder(): Promise<string | null> {
    return null;
  }
  async pickFile(): Promise<string | null> {
    return null;
  }
  async openPath(): Promise<void> {}
  async openUrl(url: string): Promise<void> {
    window.open(url, '_blank', 'noopener,noreferrer');
  }
  async revealInFolder(): Promise<void> {}
  async appVersion(): Promise<string> {
    return '0.1.4';
  }
  async checkForUpdates(): Promise<UpdateInfo> {
    return {
      currentVersion: '0.1.4',
      latestVersion: '0.1.4',
      tagName: 'v0.1.4',
      updateAvailable: false,
      releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/latest',
      releaseName: 'Flickline v0.1.4',
      releaseNotes: null,
      publishedAt: null,
      assets: [],
    };
  }
  async updateInstallKind(): Promise<UpdateInstallKind> {
    return 'manual';
  }
  async installUpdate(): Promise<void> {
    throw new Error('In-app updates are only available in the desktop app');
  }
}
