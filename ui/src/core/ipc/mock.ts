// Browser mock backend: the real Rust model (cl-wasm) + browser media
// elements + localStorage persistence. Lets the full UI run in a plain browser
// (`pnpm dev:mock`) and in tests.
//
// Methods are `async` to satisfy the asynchronous `Backend` contract (the Tauri
// backend really awaits IPC); most mock implementations complete synchronously.
/* eslint-disable @typescript-eslint/require-await */
import { storedLanguage } from '../i18n';
import { UI_VERSION } from '../version';
import { mockLayout } from './mockText';
import init, { WasmEditor, formatCaptions, initSync, parseCaptions } from '../wasm/cl_wasm.js';
import type {
  AppFolders,
  AutosaveStatus,
  Backend,
  BeatResult,
  FontInfo,
  ClockSync,
  CustomAsset,
  ExportAction,
  ExportJob,
  FittedGrade,
  GradeGoal,
  RenderedRange,
  ExportTarget,
  Filmstrip,
  FrameSource,
  MeterLevels,
  PackageReport,
  TimelineFormat,
  PlaybackStatsSnapshot,
  PreviewFrame,
  Quality,
  RelinkCandidate,
  UpdateInfo,
  UpdateInstallKind,
  PlayerWindowControls,
  WindowControls,
  MulticamRequest,
  SmartEdit,
} from './backend';
import type {
  Captions,
  AppSettings,
  ApplyResult,
  History,
  Command,
  TrackTarget,
  BackupInfo,
  ExportCaps,
  ExportSettings,
  FrameEval,
  LiveReply,
  MediaAsset,
  MediaKind,
  Project,
  ProjectMeta,
  ProjectSnapshot,
  TextSource,
  TimeRange,
  TrashedProject,
} from './model';
import type { TextLayout } from '../textLayout';
import { newMediaClip } from '../clips';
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
  general: { projectsRoot: null, autosaveSeconds: 2, language: storedLanguage(), checkUpdates: true },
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
  audio: { outputDevice: null, inputDevice: null, scrubAudio: true, recordOffsetMs: 0 },
  editing: { imageDurationMs: 5000, transitionDurationMs: 500, snapThresholdPx: 8 },
};

// Typed views of the JSON documents produced by the WASM editor.
const parseProject = (s: string): Project => JSON.parse(s) as Project;
const parseApply = (s: string): ApplyResult => JSON.parse(s) as ApplyResult;
const parseEval = (s: string): FrameEval => JSON.parse(s) as FrameEval;

export const MOCK_CAPS: ExportCaps = {
  containers: [
    { container: 'mp4', codecs: ['h264', 'hevc', 'av1'], audio: ['aac', 'mp3', 'opus'] },
    { container: 'mov', codecs: ['prores', 'h264', 'hevc'], audio: ['aac', 'wav', 'wav24'] },
    { container: 'webm', codecs: ['vp9', 'av1'], audio: ['opus'] },
    { container: 'mkv', codecs: ['h264', 'hevc', 'av1', 'prores', 'vp9'], audio: ['aac', 'opus', 'flac'] },
  ],
  codecs: [
    { codec: 'h264', encoders: ['h264_vaapi', 'libx264'], tenBit: false, alpha: [] },
    { codec: 'hevc', encoders: ['libx265'], tenBit: true, alpha: [] },
    { codec: 'av1', encoders: ['libsvtav1'], tenBit: true, alpha: [] },
    { codec: 'prores', encoders: ['prores_ks'], tenBit: true, alpha: ['mov', 'mkv'] },
    { codec: 'vp9', encoders: ['libvpx-vp9'], tenBit: true, alpha: ['webm', 'mkv'] },
  ],
  audio: ['mp3', 'aac', 'wav', 'wav24', 'flac', 'opus'],
  animations: ['gif', 'webp', 'apng'],
};

export class MockBackend implements Backend {
  readonly kind = 'mock' as const;

  readonly playerWindow: PlayerWindowControls = {
    open: () => Promise.reject(new Error('The second window needs the desktop app')),
    resized: () => undefined,
    onSize: () => () => undefined,
    fullscreen: () => Promise.resolve(),
  };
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
  /** Shown instead of the playhead while trimming or skimming. */
  private previewTime: number | null = null;
  private playStart = 0;
  private playOrigin = 0;
  private raf = 0;
  private seq = 0;
  private loop: TimeRange | null = null;
  private settings: AppSettings = DEFAULT_SETTINGS;
  private keymap: Record<string, string[]> = {};
  private saveTimer = 0;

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

  private trashed: { key: string; deletedMs: number; entry: ReturnType<typeof loadAll>[string] }[] = [];
  async deleteProject(id: string): Promise<void> {
    const all = loadAll();
    const entry = all[id];
    if (entry) this.trashed.unshift({ key: `${id}-${Date.now()}`, deletedMs: Date.now(), entry });
    delete all[id];
    saveAll(all);
  }
  async listTrash(): Promise<TrashedProject[]> {
    return this.trashed.map((t) => ({ key: t.key, deletedMs: t.deletedMs, meta: t.entry.meta }));
  }
  async restoreProject(key: string): Promise<string> {
    const t = this.trashed.find((x) => x.key === key);
    if (!t) throw new Error(`project ${key} not found`);
    this.trashed = this.trashed.filter((x) => x !== t);
    const all = loadAll();
    all[t.entry.meta.id] = t.entry;
    saveAll(all);
    return t.entry.meta.id;
  }
  async emptyTrash(key?: string): Promise<void> {
    this.trashed = key ? this.trashed.filter((t) => t.key !== key) : [];
  }
  async listBackups(): Promise<BackupInfo[]> {
    return [];
  }
  async restoreBackup(id: string): Promise<string> {
    return id;
  }
  async listTemplates(): Promise<ProjectMeta[]> {
    return [];
  }
  async saveTemplate(id: string): Promise<string> {
    return id;
  }
  async deleteTemplate(): Promise<void> {}
  async projectFromTemplate(id: string): Promise<string> {
    return id;
  }
  async packageProject(): Promise<PackageReport> {
    throw new Error('Only the desktop app can write packages');
  }
  async setZoom(factor: number): Promise<void> {
    document.documentElement.style.zoom = String(factor);
  }
  async diagnostics(): Promise<string> {
    return `Flickline (browser)\nSystem: ${navigator.userAgent}`;
  }
  async logText(): Promise<string> {
    return '';
  }
  async safeMode(): Promise<boolean> {
    return false;
  }
  async exportTimeline(format: TimelineFormat): Promise<{ text: string; notes: string[] }> {
    return { text: format, notes: ['Effects are left out'] };
  }
  async importTimeline(): Promise<{ id: string; notes: string[] }> {
    throw new Error('Only the desktop app can open timelines');
  }
  async openPackage(): Promise<string> {
    throw new Error('Only the desktop app can open packages');
  }
  async appPaths(): Promise<AppFolders> {
    return { exports: '/mock/Exports', projects: '/mock/Projects', cache: '', data: '', logs: '' };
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
  async history(): Promise<History> {
    return JSON.parse(this.editor().history()) as History;
  }
  async openScope(path: string[]): Promise<ProjectSnapshot> {
    this.pause();
    this.closeSource();
    this.position = this.editor().openScope(JSON.stringify(path), this.position);
    this.emitClock();
    this.redraw();
    return this.snapshot();
  }
  async historyJump(applied: number): Promise<ApplyResult> {
    return this.result(this.editor().historyJump(applied));
  }
  async undo(): Promise<ApplyResult> {
    return this.result(this.editor().undo());
  }
  async redo(): Promise<ApplyResult> {
    return this.result(this.editor().redo());
  }
  async snapshot(): Promise<ProjectSnapshot> {
    return JSON.parse(this.editor().fullSnapshot()) as ProjectSnapshot;
  }
  async liveUpdate(
    id: number,
    seq: number,
    commands: Command[],
    wantLayout: boolean,
    previewTime: number | null,
  ): Promise<LiveReply> {
    const r = JSON.parse(this.editor().liveUpdate(id, seq, JSON.stringify(commands), wantLayout)) as LiveReply;
    if (!r.superseded) this.previewTime = previewTime;
    this.redraw();
    return r;
  }
  async liveCommit(id: number, label: string, commands: Command[]): Promise<ApplyResult> {
    this.previewTime = null;
    const before = this.editor().rev();
    const r = parseApply(this.editor().liveCommit(id, label, JSON.stringify(commands)));
    if (r.rev !== before) this.scheduleSave();
    this.redraw();
    return r;
  }
  async liveCancel(id: number): Promise<void> {
    this.previewTime = null;
    this.editor().liveCancel(id);
    this.redraw();
  }
  previewAt(t: number | null): void {
    this.previewTime = t;
    this.redraw();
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

  importFolder(): Promise<MediaAsset[]> {
    return this.pickAndImport();
  }
  async importSequence(): Promise<MediaAsset | null> {
    return null;
  }
  async checkMedia(): Promise<number> {
    return 0;
  }
  async ensureProxies(): Promise<void> {}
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
      const ac = new OfflineAudioContext(2, 1, 48000);
      const audio = await ac.decodeAudioData(buf);
      const ch = audio.getChannelData(0);
      const sides = [ch, audio.numberOfChannels > 1 ? audio.getChannelData(1) : ch];
      const block = Math.max(1, Math.round(audio.sampleRate / 187.5));
      const out = new Int8Array(Math.ceil(ch.length / block) * 6);
      for (let i = 0, o = 0; i < ch.length; i += block, o += 6) {
        sides.forEach((side, k) => {
          let mn = 0;
          let mx = 0;
          let sum = 0;
          const to = Math.min(side.length, i + block);
          for (let j = i; j < to; j++) {
            const v = side[j] ?? 0;
            if (v < mn) mn = v;
            if (v > mx) mx = v;
            sum += v * v;
          }
          out[o + k * 3] = Math.round(mn * 127);
          out[o + k * 3 + 1] = Math.round(mx * 127);
          out[o + k * 3 + 2] = Math.round(Math.sqrt(sum / Math.max(1, to - i)) * 127);
        });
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
    const ed = this.source?.ed ?? this.ed;
    return ed && parseEval(ed.evaluate(t));
  }

  private redraw(): void {
    if (this.playing || !this.ed || !this.compositor) return;
    this.emitFrame(this.previewTime ?? this.position);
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
    if (this.source) return this.source.duration;
    const p = this.ed ? (JSON.parse(this.ed.fullSnapshot()) as ProjectSnapshot).project : null;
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
  setCompare(_x: number | null): void {}
  private rendered: RenderedRange[] = [];
  private readonly renderedSubs = new Set<(r: RenderedRange[]) => void>();
  private tellRendered(r: RenderedRange[]): void {
    this.rendered = r;
    for (const cb of this.renderedSubs) cb(r);
  }
  async renderRange(range: TimeRange): Promise<void> {
    this.tellRendered([...this.rendered, { start: range.start, duration: range.duration, fresh: true }]);
  }
  async clearRendered(): Promise<void> {
    this.tellRendered([]);
  }
  async renderedRanges(): Promise<RenderedRange[]> {
    return this.rendered;
  }
  onRenderedRanges(cb: (r: RenderedRange[]) => void): () => void {
    this.renderedSubs.add(cb);
    return () => this.renderedSubs.delete(cb);
  }
  async makeSmooth(): Promise<boolean> {
    return false;
  }
  async fitGrade(_clip: string, _t: number, goal: GradeGoal): Promise<FittedGrade> {
    const full = goal.type === 'frame' ? 10 : null;
    return { temperature: 12, tint: -4, exposure: full, contrast: full, saturation: full };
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
  onConfirmQuit(): () => void {
    return () => undefined;
  }
  quit(): void {
    window.close();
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
  async textLayout(source: TextSource, canvasW: number, canvasH: number): Promise<TextLayout> {
    return mockLayout(source, canvasW, canvasH);
  }
  async stickerSize(_id: string): Promise<[number, number] | null> {
    return [100, 100];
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

  async exportTarget(s: ExportSettings): Promise<ExportTarget> {
    const ext = s.video?.container ?? s.audio?.format ?? 'gif';
    const folder = s.folder || '/mock/Exports';
    return { path: `${folder}/${s.name}.${ext}`, folder, exists: false, freeName: s.name };
  }
  async exportCaps(): Promise<ExportCaps> {
    return MOCK_CAPS;
  }
  private jobs: ExportJob[] = [];
  private jobSubs = new Set<(jobs: ExportJob[]) => void>();
  private putJob(id: string, patch: Partial<ExportJob>): void {
    this.jobs = this.jobs.map((j) => (j.id === id ? { ...j, ...patch } : j));
    for (const cb of this.jobSubs) cb(this.jobs);
  }
  /** Pretends to write a file: two seconds per job, one after another. */
  private stepJobs(): void {
    const j = this.jobs.find((x) => x.state === 'running') ?? this.jobs.find((x) => x.state === 'queued');
    if (!j) return;
    const percent = j.progress.percent + 2.5;
    const progress = { percent, fps: 60, etaSecs: (100 - percent) / 50, frame: percent, total: 100, stage: 'video' };
    if (percent < 100) this.putJob(j.id, { state: 'running', progress });
    else {
      const result = { path: j.path, frames: 60, seconds: 2, encoder: 'mock', realtimeFactor: 1, size: 1e6 };
      this.putJob(j.id, { state: 'done', progress, result: { ...result, summary: 'mock', notice: null } });
    }
    window.setTimeout(() => this.stepJobs(), 50);
  }
  async enqueueExport(s: ExportSettings): Promise<ExportJob> {
    const job: ExportJob = {
      id: uuidv7(),
      projectName: parseProject(this.editor().snapshot()).name,
      settings: s,
      path: (await this.exportTarget(s)).path,
      state: 'queued',
      progress: { percent: 0, fps: 0, etaSecs: 0, frame: 0, total: 0, stage: '' },
      error: null,
      result: null,
      sharesPreview: false,
      added: Date.now(),
    };
    const idle = !this.jobs.some((j) => j.state === 'queued' || j.state === 'running');
    this.jobs = [...this.jobs, job];
    this.putJob(job.id, {});
    if (idle) window.setTimeout(() => this.stepJobs(), 50);
    return job;
  }
  async exportJobs(): Promise<ExportJob[]> {
    return this.jobs;
  }
  async exportAction(id: string, action: ExportAction): Promise<void> {
    if (action === 'remove') this.jobs = this.jobs.filter((j) => j.id !== id);
    else if (action === 'pause') this.putJob(id, { state: 'paused' });
    else if (action === 'cancel') this.putJob(id, { state: 'cancelled' });
    else if (action === 'resume' || action === 'retry') this.putJob(id, { state: 'queued' });
    for (const cb of this.jobSubs) cb(this.jobs);
    if (action === 'resume' || action === 'retry') this.stepJobs();
  }
  onExportJobs(cb: (jobs: ExportJob[]) => void): () => void {
    this.jobSubs.add(cb);
    return () => this.jobSubs.delete(cb);
  }

  async exportStill(): Promise<string> {
    return '/mock/Exports/frame.png';
  }

  frameUrl(t: number, maxWidth: number): string | null {
    const f = this.evalSync(Math.round(t));
    if (!f || !this.compositor) return null;
    const w = Math.min(maxWidth, f.width);
    return this.compositor.render(f, w, Math.round((w * f.height) / f.width)).toDataURL('image/png');
  }

  private customLuts: CustomAsset[] = [];
  private customStickers: CustomAsset[] = [];
  private meterSubs = new Set<(m: MeterLevels) => void>();
  private recordingStart = 0;
  private recordingTimer = 0;

  readCaptions(): Promise<Captions> {
    return Promise.reject(new Error('Only the desktop app can read files by path'));
  }
  async parseCaptions(bytes: Uint8Array, ext: string): Promise<Captions> {
    return JSON.parse(parseCaptions(new TextDecoder().decode(bytes), ext)) as Captions;
  }
  async exportCaptions(_trackId: string | null, format: 'srt' | 'vtt' | 'lrc', path?: string): Promise<string> {
    const cues = parseProject(this.editor().snapshot())
      .timeline.tracks.flatMap((t) => t.clips)
      .flatMap((c) =>
        c.kind.type === 'caption'
          ? [{ start: c.start, end: c.start + c.duration, text: c.kind.text, spans: c.kind.spans }]
          : [],
      );
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([formatCaptions(JSON.stringify(cues), format)], { type: 'text/plain' }));
    a.download = path ?? `captions.${format}`;
    a.click();
    URL.revokeObjectURL(a.href);
    return a.download;
  }
  async playbackStats(): Promise<PlaybackStatsSnapshot | null> {
    return { rendered: this.seq, dropped: 0, lastRenderUs: 1200, audioUnderruns: 0 };
  }
  onMeters(cb: (m: MeterLevels) => void): () => void {
    this.meterSubs.add(cb);
    return () => this.meterSubs.delete(cb);
  }
  /** The shown source file as a project of its own, and the playhead to go back to. */
  private source: { ed: WasmEditor; at: number; duration: number } | null = null;
  private closeSource(): void {
    if (!this.source) return;
    this.position = this.source.at;
    this.source.ed.free();
    this.source = null;
  }
  async sourcePreview(mediaId: string | null): Promise<void> {
    this.pause();
    const at = this.source?.at ?? this.position;
    this.closeSource();
    const a = mediaId && parseProject(this.editor().snapshot()).media[mediaId];
    if (a) {
      const ed = WasmEditor.newProject('source');
      ed.apply(JSON.stringify({ type: 'importMedia', assets: [a] } satisfies Command));
      const clips = [newMediaClip(a)];
      ed.apply(JSON.stringify({ type: 'insertClips', at: 0, track: { type: 'auto' }, clips } satisfies Command));
      this.source = { ed, at, duration: clips[0]?.duration ?? 0 };
      this.position = 0;
    }
    this.emitClock();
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
  duckToKeyframes(): Promise<SmartEdit> {
    return Promise.reject(new Error('Ducking to keyframes needs the desktop app'));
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
  private recordingAt = 0;
  async startRecording(play: boolean): Promise<void> {
    this.recordingStart = performance.now();
    this.recordingAt = this.position;
    if (play) this.play(1);
  }
  async armRecording(on: boolean): Promise<void> {
    window.clearInterval(this.recordingTimer);
    if (!on) {
      for (const cb of this.meterSubs) cb({ peakL: 0, peakR: 0, rmsL: 0, rmsR: 0 });
      return;
    }
    this.recordingTimer = window.setInterval(() => {
      const v = 0.25 + 0.35 * Math.abs(Math.sin(performance.now() / 180));
      for (const cb of this.meterSubs) cb({ peakL: v, peakR: v, rmsL: v * 0.7, rmsR: v * 0.7 });
    }, 50);
  }
  async stopRecording(): Promise<string | null> {
    const at = this.recordingAt;
    this.pause();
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
  async addStickers(): Promise<CustomAsset[]> {
    return [];
  }
  async deleteCustomAsset(id: string): Promise<void> {
    this.customStickers = this.customStickers.filter((s) => s.id !== id);
    this.customLuts = this.customLuts.filter((s) => s.id !== id);
  }
  private lib: string | null = null;
  async library(): Promise<unknown> {
    return this.lib ? (JSON.parse(this.lib) as unknown) : null;
  }
  async setLibrary(value: unknown): Promise<void> {
    this.lib = JSON.stringify(value);
  }
  async exportPresets(name: string, presets: unknown): Promise<string | null> {
    const blob = new Blob([JSON.stringify({ flickline: 'presets', version: 1, presets })]);
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `${name}.flpreset`;
    a.click();
    URL.revokeObjectURL(a.href);
    return a.download;
  }
  async importPresets(): Promise<unknown> {
    return null;
  }
  async sampleSourceColor(): Promise<[number, number, number] | null> {
    return null;
  }
  async listAdapters(): Promise<string[]> {
    return ['Mock GPU'];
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
  async saveText(_title: string, name: string, text: string): Promise<string | null> {
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([text]));
    a.download = name;
    a.click();
    URL.revokeObjectURL(a.href);
    return name;
  }
  async openText(): Promise<string | null> {
    return null;
  }
  async openPath(): Promise<void> {}
  async openUrl(url: string): Promise<void> {
    window.open(url, '_blank', 'noopener,noreferrer');
  }
  async revealInFolder(): Promise<void> {}
  async appVersion(): Promise<string> {
    return UI_VERSION;
  }
  async checkForUpdates(): Promise<UpdateInfo> {
    return {
      currentVersion: UI_VERSION,
      latestVersion: UI_VERSION,
      tagName: `v${UI_VERSION}`,
      updateAvailable: false,
      releaseUrl: 'https://github.com/sohaib572010-cmd/flickline/releases/latest',
      releaseName: `Flickline v${UI_VERSION}`,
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
