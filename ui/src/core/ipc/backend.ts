// Backend abstraction: the Tauri app and the browser mock (WASM model)
// implement the same surface (PLAN §19).
import type {
  AppSettings,
  ApplyResult,
  Command,
  ExportResult,
  ExportSettings,
  FrameEval,
  MediaAsset,
  Progress,
  Project,
  ProjectMeta,
  TextStyle,
  TimeRange,
} from './model';

export type Quality = 'full' | 'half' | 'quarter';

/** A decoded preview frame ready for presentation. */
export type PreviewFrame =
  | {
      kind: 'i420';
      seq: number;
      pts: number;
      width: number;
      height: number;
      yStride: number;
      cStride: number;
      data: Uint8Array;
      renderUs: number;
      flush?: boolean;
    }
  | { kind: 'canvas'; seq: number; pts: number; canvas: HTMLCanvasElement | OffscreenCanvas };

export interface FrameSource {
  /** Starts delivering frames; returns a stop function. */
  subscribe(onFrame: (f: PreviewFrame) => void): () => void;
}

export interface ClockSync {
  /** Playhead in flicks at `at` (performance.now() ms). */
  time: number;
  at: number;
  rate: number;
  playing: boolean;
}

export interface Filmstrip {
  /** Seconds per thumbnail. */
  level: number;
  thumbWidth: number;
  thumbHeight: number;
  perSheet: number;
  sheets: string[];
}

export interface AutosaveStatus {
  state: 'saved' | 'saving' | 'failed';
  at: number;
  message?: string;
}

export interface PlaybackStatsSnapshot {
  rendered: number;
  dropped: number;
  lastRenderUs: number;
  audioUnderruns: number;
}

export interface MeterLevels {
  peakL: number;
  peakR: number;
  rmsL: number;
  rmsR: number;
}

export interface BeatResult {
  onsets: number[];
  bpm: number | null;
}

export interface RelinkCandidate {
  id: string;
  path: string;
}

/** A font family and the scripts it covers (cl-render `FontInfo`). */
export interface FontInfo {
  family: string;
  scripts: string[];
  monospace: boolean;
  /** File name of an imported font (served at `cl-media://localhost/font/<file>`). */
  userFile: string | null;
  /** Relative path of a bundled font (served at `cl-media://localhost/font/bundled/<path>`). */
  bundledFile?: string | null;
  faces: number;
}

export interface CustomAsset {
  id: string;
  name: string;
  category: string;
  path: string;
}

export interface UpdateAsset {
  name: string;
  downloadUrl: string;
  size: number;
}

export interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  tagName: string;
  updateAvailable: boolean;
  releaseUrl: string;
  releaseName: string | null;
  releaseNotes: string | null;
  publishedAt: string | null;
  assets: UpdateAsset[];
}

/**
 * How the running copy was installed. Everything except `manual` can download,
 * verify and install updates in-app; `manual` (portable archives, Flatpak, dev
 * builds) falls back to opening the download page.
 */
export type UpdateInstallKind = 'nsis' | 'appimage' | 'deb' | 'rpm' | 'manual';

/** Progress of an in-app update, streamed from the backend. */
export type UpdateProgress =
  | { phase: 'downloading'; downloaded: number; total: number | null }
  | { phase: 'installing' }
  | { phase: 'restarting' };

/** Client-side-decorated window controls (PLAN §16.1: `decorations: false`). */
export interface WindowControls {
  minimize(): void;
  toggleMaximize(): void;
  close(): void;
}

export interface SmartEdit {
  amount: number;
  result: ApplyResult | null;
}

export interface MulticamRequest {
  clips: string[];
  media: string[];
  sync: 'audio' | 'timeline' | 'start';
  audioAngle?: number | null;
  name?: string | null;
}

export interface JobProgress {
  jobId: string;
  kind: string;
  progress: number;
  mediaId?: string | null;
}

export interface Backend {
  readonly kind: 'tauri' | 'mock';
  readonly window: WindowControls;
  /**
   * Native file drops with absolute paths. Tauri intercepts OS drops before the
   * DOM sees them; the browser mock delivers `File`s through DOM events instead
   * and returns a no-op unsubscribe here.
   */
  onFileDrop(
    cb: (
      e: { kind: 'enter' | 'leave' } | { kind: 'drop'; paths: string[]; position?: { x: number; y: number } },
    ) => void,
  ): () => void;
  listProjects(): Promise<ProjectMeta[]>;
  createProject(name: string): Promise<Project>;
  openProject(id: string): Promise<Project>;
  closeProject(): Promise<void>;
  saveProject(): Promise<void>;
  renameProject(id: string, name: string): Promise<void>;
  duplicateProject(id: string): Promise<void>;
  deleteProject(id: string): Promise<void>;

  apply(cmd: Command): Promise<ApplyResult>;
  beginTransaction(label: string): Promise<void>;
  commitTransaction(): Promise<ApplyResult>;
  rollbackTransaction(): Promise<ApplyResult>;
  undo(): Promise<ApplyResult>;
  redo(): Promise<ApplyResult>;
  snapshot(): Promise<Project>;

  /** Opens a picker and imports the chosen files. */
  pickAndImport(): Promise<MediaAsset[]>;
  /** Imports dropped files (`File` in the browser, paths in Tauri). */
  importFiles(files: File[] | string[]): Promise<MediaAsset[]>;
  posterUrl(media: MediaAsset): string | null;
  projectCoverUrl(meta: ProjectMeta): string | null;
  /** Engine-rendered dedicated thumbnail of an effect/transition/filter/animation (null when unavailable). */
  fxThumbUrl(kind: 'effect' | 'transition' | 'filter' | 'animation', id: string): string | null;
  filmstrip(media: MediaAsset): Promise<Filmstrip | null>;
  waveform(media: MediaAsset): Promise<Int8Array | null>;

  evaluate(t: number): Promise<FrameEval>;
  previewConfigure(width: number, height: number, quality: Quality): void;
  seek(t: number, scrub: boolean): void;
  play(rate: number): void;
  /** `at`: where the UI froze the playhead (flicks); used if it matches the audio. */
  pause(at?: number): void;
  setLoop(range: TimeRange | null): void;
  readonly frames: FrameSource;
  onClock(cb: (c: ClockSync) => void): () => void;
  onAutosave(cb: (s: AutosaveStatus) => void): () => void;
  onProjectPatch(cb: (r: ApplyResult) => void): () => void;
  onErrorToast(cb: (msg: string) => void): () => void;
  onReturnHome(cb: () => void): () => void;
  listFonts(): Promise<string[]>;
  fontCatalog(): Promise<FontInfo[]>;
  /** Opens a file picker and imports .ttf/.otf/.ttc fonts; returns new families. */
  importFonts(): Promise<string[]>;
  /** Rescans installed fonts; returns the family count. */
  reloadFonts(): Promise<number>;
  /** URL serving an imported or bundled font file, for CSS @font-face previews. */
  fontUrl(userFile: string): string | null;
  /** URL serving a bundled sound effect WAV (`sfx/<id>.wav`) for instant preview. */
  sfxUrl(file: string): string | null;
  measureText(content: string, style: TextStyle, canvasW: number, canvasH: number): Promise<[number, number] | null>;

  getSettings(): Promise<AppSettings>;
  setSettings(s: AppSettings): Promise<void>;
  getKeymap(): Promise<Record<string, string[]>>;
  setKeymap(k: Record<string, string[]>): Promise<void>;

  estimateExport(s: ExportSettings): Promise<number>;
  startExport(s: ExportSettings, onProgress: (p: Progress) => void): Promise<ExportResult>;
  cancelExport(): Promise<void>;
  exportFrame(t: number): Promise<string>;
  exportCaptions(trackId: string | null, format: 'srt' | 'vtt' | 'lrc', path?: string): Promise<string>;

  playbackStats(): Promise<PlaybackStatsSnapshot | null>;
  onMeters(cb: (m: MeterLevels) => void): () => void;
  sourcePreview(mediaId: string | null): Promise<void>;
  generateProxy(mediaId: string): void;
  /** Builds a multicam clip from timeline clips / bin media (synced by audio, timeline or start). */
  createMulticam(req: MulticamRequest): Promise<ApplyResult>;
  /** Splits a clip at shot changes (`sensitivity` 0..1); `amount` = cuts made. */
  splitAtScenes(clipId: string, sensitivity: number): Promise<SmartEdit>;
  /** Ripple-deletes silences from a clip; `amount` = seconds removed. */
  removeSilences(clipId: string, noiseDb: number, minSecs: number, padding: number): Promise<SmartEdit>;
  /** Angle viewer: the preview shows every multicam angle in a grid. */
  setMulticamView(on: boolean): void;
  /** Analyzes a video's camera motion for stabilization (progress via `onJobProgress`). */
  analyzeMotion(mediaId: string): void;
  /** Background job progress (`progress` 0..1, 1 = done, -1 = failed/cancelled). */
  onJobProgress(cb: (p: JobProgress) => void): () => void;
  cancelJob(jobId: string): void;

  listAudioDevices(): Promise<string[]>;
  listInputDevices(): Promise<string[]>;
  setAudioDevice(name: string | null): Promise<void>;
  measureLoudness(clipId: string): Promise<number>;
  detectBeats(clipId: string, sensitivity: number): Promise<BeatResult>;
  startRecording(): Promise<void>;
  stopRecording(at: number): Promise<string | null>;

  relinkMedia(id: string, path: string): Promise<MediaAsset>;
  findRelinkCandidates(folder: string): Promise<RelinkCandidate[]>;
  extractAudio(mediaId: string): Promise<MediaAsset>;

  importLut(): Promise<CustomAsset | null>;
  listCustomLuts(): Promise<CustomAsset[]>;
  importStickers(): Promise<CustomAsset[]>;
  listCustomStickers(): Promise<CustomAsset[]>;

  cacheSizeBytes(): Promise<number>;
  clearCache(): Promise<number>;
  setCover(frameTime: number | null, imagePath: string | null): Promise<string>;

  pickFolder(title?: string): Promise<string | null>;
  pickFile(title: string, extensions: string[]): Promise<string | null>;
  openPath(path: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  revealInFolder(path: string): Promise<void>;
  appVersion(): Promise<string>;
  checkForUpdates(): Promise<UpdateInfo>;
  updateInstallKind(): Promise<UpdateInstallKind>;
  /** Downloads, verifies and installs the latest release, then restarts the app (does not resolve on success). */
  installUpdate(onProgress: (p: UpdateProgress) => void): Promise<void>;
}
