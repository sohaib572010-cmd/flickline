// Backend abstraction: the Tauri app and the browser mock (WASM model)
// implement the same surface (PLAN §19).
import type {
  Captions,
  AppSettings,
  ApplyResult,
  History,
  Command,
  BackupInfo,
  ExportCaps,
  ExportResult,
  ExportSettings,
  ImageFormat,
  FrameEval,
  LiveReply,
  MediaAsset,
  Progress,
  Project,
  ProjectMeta,
  ProjectSnapshot,
  Rational,
  TextSource,
  TimeRange,
  TrashedProject,
} from './model';
import type { TextLayout } from '../textLayout';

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
      /** Rendered for the paused playhead or while scrubbing (not playback look-ahead). */
      still?: boolean;
      /** Newest gesture step the picture shows (0 = the committed project). */
      live?: number;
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
  /** Loudness in LUFS since playback began. */
  momentary?: number | null;
  shortTerm?: number | null;
  integrated?: number | null;
  tracks?: { track: string; peak: number; rms: number }[];
}

export interface BeatResult {
  onsets: number[];
  bpm: number | null;
}

/** Folders the app uses. */
export interface AppFolders {
  exports: string;
  projects: string;
  cache: string;
  data: string;
  logs: string;
}

export interface ExportTarget {
  path: string;
  folder: string;
  exists: boolean;
  /** A variation of the name that is not taken. */
  freeName: string;
}

export type ExportJobState = 'queued' | 'running' | 'paused' | 'done' | 'failed' | 'cancelled';
export type ExportAction = 'pause' | 'resume' | 'cancel' | 'retry' | 'remove' | 'up' | 'down';

/** An entry of the export queue. */
export interface ExportJob {
  id: string;
  projectName: string;
  settings: ExportSettings;
  path: string;
  state: ExportJobState;
  progress: Progress;
  error: string | null;
  result: ExportResult | null;
  /** The preview rests while this one runs, because little memory was free. */
  sharesPreview: boolean;
  added: number;
}

/** How a still frame is saved. An empty folder means the exports folder. */
export interface StillOptions {
  folder?: string;
  format?: ImageFormat;
  /** Pixels; none = as wide as the canvas. */
  width?: number | null;
}

export interface PackageOptions {
  folder: string;
  zip: boolean;
  /** Keep only the parts of videos that are used, plus two seconds. */
  trim: boolean;
  /** Also take files no clip uses. */
  unused: boolean;
}

export type TimelineFormat = 'otio' | 'fcpxml' | 'edl';

export interface PackageReport {
  path: string;
  files: number;
  bytes: number;
  missing: string[];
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
/** The window for a second screen that shows only the picture. */
export interface PlayerWindowControls {
  open(): Promise<void>;
  /** From that window: its size in device pixels. */
  resized(width: number, height: number): void;
  /** In the main window: that size, `null` once it is closed. */
  onSize(cb: (size: [number, number] | null) => void): () => void;
  /** Without an argument: the other state. */
  fullscreen(on?: boolean): Promise<void>;
}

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

/** A part of the timeline that was drawn ahead of time. */
export interface RenderedRange {
  start: number;
  duration: number;
  /** Nothing changed there since. */
  fresh: boolean;
}

/** A place of the canvas (0 to 1) becomes neutral, or the clip looks like another frame. */
export type GradeGoal = { type: 'neutral'; x: number; y: number } | { type: 'frame'; time: number };
export interface FittedGrade {
  temperature: number;
  tint: number;
  exposure: number | null;
  contrast: number | null;
  saturation: number | null;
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
  readonly playerWindow: PlayerWindowControls;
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
  /** Moves the project to the trash (restorable for 30 days). */
  deleteProject(id: string): Promise<void>;
  listTrash(): Promise<TrashedProject[]>;
  /** Restores a trashed project; returns its id. */
  restoreProject(key: string): Promise<string>;
  /** Permanently deletes one trashed project, or all of them. */
  emptyTrash(key?: string): Promise<void>;
  appPaths(): Promise<AppFolders>;
  /** Zooms the whole page of this window (1 = 100 %). */
  setZoom(factor: number): Promise<void>;
  /** Facts for a bug report; without `paths` no file names or folders. */
  diagnostics(paths: boolean): Promise<string>;
  logText(paths: boolean): Promise<string>;
  /** Started without stored settings and graphics drivers after failed starts. */
  safeMode(): Promise<boolean>;
  listBackups(id: string): Promise<BackupInfo[]>;
  /** Opens an earlier state as a project of its own; returns its id. */
  restoreBackup(id: string, at: number): Promise<string>;
  listTemplates(): Promise<ProjectMeta[]>;
  saveTemplate(id: string, name: string): Promise<string>;
  deleteTemplate(id: string): Promise<void>;
  projectFromTemplate(id: string, name: string): Promise<string>;
  /** Copies the open project with all its files into one folder or zip. Progress: job `package`. */
  packageProject(o: PackageOptions): Promise<PackageReport>;
  /** Opens a package; returns the id of the new project. */
  openPackage(path: string): Promise<string>;
  /** The open project for other programs, with what could not be carried over. */
  exportTimeline(format: TimelineFormat): Promise<{ text: string; notes: string[] }>;
  /** Makes a project of an OTIO file. */
  importTimeline(path: string): Promise<{ id: string; notes: string[] }>;

  apply(cmd: Command): Promise<ApplyResult>;
  beginTransaction(label: string): Promise<void>;
  commitTransaction(): Promise<ApplyResult>;
  rollbackTransaction(): Promise<ApplyResult>;
  undo(): Promise<ApplyResult>;
  redo(): Promise<ApplyResult>;
  /** Names of all undo steps, oldest first, and how many are in effect. */
  history(): Promise<History>;
  historyJump(applied: number): Promise<ApplyResult>;
  /** Opens the timeline inside a compound clip (from the outermost one); empty: the project's own. */
  openScope(path: string[]): Promise<ProjectSnapshot>;
  /** The project with its revision and undo labels. */
  snapshot(): Promise<ProjectSnapshot>;

  /**
   * Shows a running gesture without changing the project. `commands` describe
   * the whole gesture; `seq` grows across all gestures. Use `core/live.ts`.
   */
  liveUpdate(
    id: number,
    seq: number,
    commands: Command[],
    wantLayout: boolean,
    previewTime: number | null,
  ): Promise<LiveReply>;
  /** Ends a gesture as one undo step (no change: same revision). */
  liveCommit(id: number, label: string, commands: Command[]): Promise<ApplyResult>;
  liveCancel(id: number): Promise<void>;
  /** Shows another time than the playhead (trimming, skimming); `null` ends it. */
  previewAt(t: number | null): void;

  /** Opens a picker and imports the chosen files. */
  pickAndImport(): Promise<MediaAsset[]>;
  /** Asks for a folder and imports what is in it; its folders become folders of the bin. */
  importFolder(): Promise<MediaAsset[]>;
  /** Asks for the first of a row of numbered pictures and imports them as one video; `null` when cancelled. */
  importSequence(fps: Rational): Promise<MediaAsset | null>;
  /** Notices files that went missing or came back; returns how many are missing. */
  checkMedia(): Promise<number>;
  /** Makes the proxies the project asks for, in the background. */
  ensureProxies(): Promise<void>;
  /** Imports dropped files (`File` in the browser, paths in Tauri). */
  importFiles(files: File[] | string[]): Promise<MediaAsset[]>;
  posterUrl(media: MediaAsset): string | null;
  projectCoverUrl(meta: ProjectMeta): string | null;
  /** Engine-rendered dedicated thumbnail of an effect/transition/filter/animation (null when unavailable). */
  fxThumbUrl(kind: 'effect' | 'transition' | 'filter' | 'animation', id: string): string | null;
  filmstrip(media: MediaAsset): Promise<Filmstrip | null>;
  /** Per 256 samples at 48 kHz: lowest, highest, RMS of the left, then of the right side. */
  waveform(media: MediaAsset): Promise<Int8Array | null>;

  evaluate(t: number): Promise<FrameEval>;
  previewConfigure(width: number, height: number, quality: Quality): void;
  seek(t: number, scrub: boolean): void;
  play(rate: number): void;
  /** `at`: where the UI froze the playhead (flicks); used if it matches the audio. */
  pause(at?: number): void;
  setLoop(range: TimeRange | null): void;
  /** Left of `x` (0 to 1) the preview shows clips without their colour work; `null` ends it. */
  setCompare(x: number | null): void;
  /** Draws a part of the timeline ahead of time (job `render`). */
  renderRange(range: TimeRange): Promise<void>;
  clearRendered(): Promise<void>;
  renderedRanges(): Promise<RenderedRange[]>;
  onRenderedRanges(cb: (r: RenderedRange[]) => void): () => void;
  /** Computes pictures between the frames of a slowed clip (job `smooth-<clip>`); `false`: nothing to do. */
  makeSmooth(clip: string): Promise<boolean>;
  /** Colour settings that reach `goal`, from the clip's picture at `t`. */
  fitGrade(clip: string, t: number, goal: GradeGoal): Promise<FittedGrade>;
  readonly frames: FrameSource;
  onClock(cb: (c: ClockSync) => void): () => void;
  onAutosave(cb: (s: AutosaveStatus) => void): () => void;
  onProjectPatch(cb: (r: ApplyResult) => void): () => void;
  onErrorToast(cb: (msg: string) => void): () => void;
  onReturnHome(cb: () => void): () => void;
  /** The window was closed while an export runs. */
  onConfirmQuit(cb: () => void): () => void;
  /** Ends the app although exports are running. */
  quit(): void;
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
  /** Lines and caret positions of a text exactly as it is drawn. */
  textLayout(source: TextSource, canvasW: number, canvasH: number): Promise<TextLayout>;
  /** Pixel size of a sticker's picture; `null` if it is missing. */
  stickerSize(id: string): Promise<[number, number] | null>;

  getSettings(): Promise<AppSettings>;
  setSettings(s: AppSettings): Promise<void>;
  getKeymap(): Promise<Record<string, string[]>>;
  setKeymap(k: Record<string, string[]>): Promise<void>;

  estimateExport(s: ExportSettings): Promise<number>;
  /** Where these settings would write; `folder: ''` means the default folder. */
  exportTarget(s: ExportSettings): Promise<ExportTarget>;
  exportCaps(): Promise<ExportCaps>;
  /** Puts an export of the project as it is now into the queue. */
  enqueueExport(s: ExportSettings): Promise<ExportJob>;
  exportJobs(): Promise<ExportJob[]>;
  exportAction(id: string, action: ExportAction): Promise<void>;
  onExportJobs(cb: (jobs: ExportJob[]) => void): () => void;
  /** Saves the frame at `t` as a picture; returns its path. */
  exportStill(t: number, o: StillOptions): Promise<string>;
  /** URL of a small picture of the frame at `t`, for dialogs (writes no file). */
  frameUrl(t: number, maxWidth: number): string | null;
  /** Reads a caption file (SRT, VTT, LRC, ASS, SSA) in any common encoding. */
  parseCaptions(bytes: Uint8Array, ext: string): Promise<Captions>;
  /** Captions of a file on disk. */
  readCaptions(path: string): Promise<Captions>;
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
  /** Writes a track's ducking as volume keyframes on its clips; `amount` = clips changed. */
  duckToKeyframes(trackId: string): Promise<SmartEdit>;
  /** Angle viewer: the preview shows every multicam angle in a grid. */
  setMulticamView(on: boolean): void;
  /** Analyzes a video's camera motion for stabilization (progress via `onJobProgress`). */
  analyzeMotion(mediaId: string): void;
  /** Background job progress (`progress` 0..1, 1 = done, -1 = failed/cancelled). */
  onJobProgress(cb: (p: JobProgress) => void): () => void;
  cancelJob(jobId: string): void;

  /** Names of the graphics cards. */
  listAdapters(): Promise<string[]>;
  listAudioDevices(): Promise<string[]>;
  listInputDevices(): Promise<string[]>;
  setAudioDevice(name: string | null): Promise<void>;
  measureLoudness(clipId: string): Promise<number>;
  detectBeats(clipId: string, sensitivity: number): Promise<BeatResult>;
  /** Opens or lets go of the microphone; its level comes with `onMeters`. */
  armRecording(on: boolean): Promise<void>;
  /** Records from the playhead on; `play`: the project plays along. */
  startRecording(play: boolean): Promise<void>;
  /** Ends the take and inserts it; `replace`: earlier takes there are turned off. */
  stopRecording(replace: boolean): Promise<string | null>;

  relinkMedia(id: string, path: string): Promise<MediaAsset>;
  findRelinkCandidates(folder: string): Promise<RelinkCandidate[]>;
  extractAudio(mediaId: string): Promise<MediaAsset>;

  importLut(): Promise<CustomAsset | null>;
  listCustomLuts(): Promise<CustomAsset[]>;
  importStickers(): Promise<CustomAsset[]>;
  listCustomStickers(): Promise<CustomAsset[]>;
  /** Copies picture files into the sticker library. */
  addStickers(paths: string[]): Promise<CustomAsset[]>;
  /** Deletes the file of an imported sticker or LUT. */
  deleteCustomAsset(id: string): Promise<void>;
  /** The user's library (`core/library.ts`), `null` when there is none yet. */
  library(): Promise<unknown>;
  setLibrary(value: unknown): Promise<void>;
  /** Asks for a file and writes presets to it; `null` when cancelled. */
  exportPresets(name: string, presets: unknown): Promise<string | null>;
  /** Asks for a preset file; `null` when cancelled. */
  importPresets(): Promise<unknown>;
  /** The colour (display RGB, 0 to 1) of a clip's own picture at a place on the canvas (0 to 1). */
  sampleSourceColor(clip: string, t: number, x: number, y: number): Promise<[number, number, number] | null>;

  cacheSizeBytes(): Promise<number>;
  clearCache(): Promise<number>;
  setCover(frameTime: number | null, imagePath: string | null): Promise<string>;

  pickFolder(title?: string): Promise<string | null>;
  pickFile(title: string, extensions: string[]): Promise<string | null>;
  /** Asks where to save a text file and writes it; `null` when cancelled. */
  saveText(title: string, name: string, text: string): Promise<string | null>;
  /** Asks for a text file and reads it; `null` when cancelled. */
  openText(title: string, extensions: string[]): Promise<string | null>;
  openPath(path: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  revealInFolder(path: string): Promise<void>;
  appVersion(): Promise<string>;
  checkForUpdates(): Promise<UpdateInfo>;
  updateInstallKind(): Promise<UpdateInstallKind>;
  /** Downloads, verifies and installs the latest release, then restarts the app (does not resolve on success). */
  installUpdate(onProgress: (p: UpdateProgress) => void): Promise<void>;
}
