// Tauri backend: commands via `invoke`, events via `listen`, preview frames
// via the `cl-frame://` custom URI scheme (ADR-0007), thumbnails and
// waveforms via `cl-media://`.
import { Channel, invoke } from '@tauri-apps/api/core';
import { emit, listen } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type {
  AppFolders,
  AutosaveStatus,
  Backend,
  BeatResult,
  ClockSync,
  CustomAsset,
  ExportAction,
  ExportJob,
  ExportTarget,
  Filmstrip,
  FontInfo,
  FrameSource,
  FittedGrade,
  GradeGoal,
  JobProgress,
  RenderedRange,
  MulticamRequest,
  SmartEdit,
  StillOptions,
  MeterLevels,
  PackageOptions,
  PackageReport,
  TimelineFormat,
  PlaybackStatsSnapshot,
  PreviewFrame,
  Quality,
  RelinkCandidate,
  UpdateInfo,
  UpdateInstallKind,
  UpdateProgress,
  PlayerWindowControls,
  WindowControls,
} from './backend';
import type {
  Captions,
  AppSettings,
  ApplyResult,
  History,
  Command,
  BackupInfo,
  ExportCaps,
  ExportSettings,
  FrameEval,
  LiveReply,
  MediaAsset,
  Project,
  ProjectMeta,
  ProjectSnapshot,
  Rational,
  TextSource,
  TimeRange,
  TrashedProject,
} from './model';
import type { TextLayout } from '../textLayout';

const HEADER = 48;

/** Decodes a CLF1 frame packet (cl-engine/src/packet.rs). */
export function decodePacket(buf: ArrayBuffer): PreviewFrame | null {
  if (buf.byteLength < HEADER) return null;
  const v = new DataView(buf);
  if (v.getUint32(0, true) !== 0x31464c43) return null; // "CLF1"
  return {
    kind: 'i420',
    seq: Number(v.getBigUint64(8, true)),
    pts: Number(v.getBigInt64(16, true)),
    width: v.getUint32(24, true),
    height: v.getUint32(28, true),
    yStride: v.getUint32(32, true),
    cStride: v.getUint32(36, true),
    renderUs: v.getUint32(40, true),
    flush: (v.getUint32(4, true) & 4) !== 0,
    still: (v.getUint32(4, true) & 3) !== 0,
    live: v.getUint32(44, true),
    data: new Uint8Array(buf, HEADER),
  };
}

// WebKitGTK (Linux) serves custom schemes as `<scheme>://localhost/…`;
// WebView2 (Windows) only allows them as `http://<scheme>.localhost/…`.
const IS_WINDOWS = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);
const scheme = (name: string, path: string): string =>
  IS_WINDOWS ? `http://${name}.localhost/${path}` : `${name}://localhost/${path}`;

export class TauriBackend implements Backend {
  readonly kind = 'tauri' as const;
  private frameUrls = 0;

  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- names the payload at the call
  private on<T>(event: string, cb: (payload: T) => void): () => void {
    let un: (() => void) | null = null;
    let stopped = false;
    void listen<T>(event, (e) => cb(e.payload)).then((u) => (stopped ? u() : (un = u)));
    return () => {
      stopped = true;
      un?.();
    };
  }

  readonly window: WindowControls = {
    minimize: () => void getCurrentWindow().minimize(),
    toggleMaximize: () => void getCurrentWindow().toggleMaximize(),
    close: () => void getCurrentWindow().close(),
  };

  readonly playerWindow: PlayerWindowControls = {
    open: () => invoke('open_player_window'),
    resized: (width, height) => void emit('player_window', [width, height]),
    onSize: (cb) => this.on<[number, number] | null>('player_window', cb),
    fullscreen: async (on) => {
      const w = getCurrentWindow();
      await w.setFullscreen(on ?? !(await w.isFullscreen()));
    },
  };

  onFileDrop(
    cb: (
      e: { kind: 'enter' | 'leave' } | { kind: 'drop'; paths: string[]; position?: { x: number; y: number } },
    ) => void,
  ): () => void {
    let un: (() => void) | null = null;
    let stopped = false;
    void getCurrentWebview()
      .onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === 'enter') cb({ kind: 'enter' });
        else if (p.type === 'leave') cb({ kind: 'leave' });
        else if (p.type === 'drop')
          cb(
            p.position
              ? { kind: 'drop', paths: p.paths, position: { x: p.position.x, y: p.position.y } }
              : { kind: 'drop', paths: p.paths },
          );
      })
      .then((u) => {
        if (stopped) u();
        else un = u;
      });
    return () => {
      stopped = true;
      un?.();
    };
  }

  listProjects(): Promise<ProjectMeta[]> {
    return invoke('list_projects');
  }
  createProject(name: string): Promise<Project> {
    return invoke('create_project', { name });
  }
  openProject(id: string): Promise<Project> {
    return invoke('open_project', { id });
  }
  closeProject(): Promise<void> {
    return invoke('close_project');
  }
  saveProject(): Promise<void> {
    return invoke('save_project');
  }
  renameProject(id: string, name: string): Promise<void> {
    return invoke('rename_project', { id, name });
  }
  duplicateProject(id: string): Promise<void> {
    return invoke('duplicate_project', { id });
  }
  deleteProject(id: string): Promise<void> {
    return invoke('delete_project', { id });
  }
  listTrash(): Promise<TrashedProject[]> {
    return invoke('list_trash');
  }
  restoreProject(key: string): Promise<string> {
    return invoke('restore_project', { key });
  }
  emptyTrash(key?: string): Promise<void> {
    return invoke('empty_trash', { key: key ?? null });
  }
  appPaths(): Promise<AppFolders> {
    return invoke('get_app_paths');
  }
  listBackups(id: string): Promise<BackupInfo[]> {
    return invoke('list_backups', { id });
  }
  restoreBackup(id: string, at: number): Promise<string> {
    return invoke('restore_backup', { id, at });
  }
  listTemplates(): Promise<ProjectMeta[]> {
    return invoke('list_templates');
  }
  saveTemplate(id: string, name: string): Promise<string> {
    return invoke('save_template', { id, name });
  }
  deleteTemplate(id: string): Promise<void> {
    return invoke('delete_template', { id });
  }
  projectFromTemplate(id: string, name: string): Promise<string> {
    return invoke('project_from_template', { id, name });
  }
  packageProject(o: PackageOptions): Promise<PackageReport> {
    return invoke('package_project', { options: o });
  }
  setZoom(factor: number): Promise<void> {
    return getCurrentWebview().setZoom(factor);
  }
  diagnostics(paths: boolean): Promise<string> {
    return invoke('diagnostics', { paths });
  }
  logText(paths: boolean): Promise<string> {
    return invoke('log_text', { paths });
  }
  safeMode(): Promise<boolean> {
    return invoke('safe_mode');
  }
  exportTimeline(format: TimelineFormat): Promise<{ text: string; notes: string[] }> {
    return invoke('export_timeline', { format });
  }
  importTimeline(path: string): Promise<{ id: string; notes: string[] }> {
    return invoke('import_timeline', { path });
  }
  openPackage(path: string): Promise<string> {
    return invoke('open_package', { path });
  }
  apply(cmd: Command): Promise<ApplyResult> {
    return invoke('apply_command', { cmd });
  }
  beginTransaction(label: string): Promise<void> {
    return invoke('begin_transaction', { label });
  }
  commitTransaction(): Promise<ApplyResult> {
    return invoke('commit_transaction');
  }
  rollbackTransaction(): Promise<ApplyResult> {
    return invoke('rollback_transaction');
  }
  history(): Promise<History> {
    return invoke('history');
  }
  openScope(path: string[]): Promise<ProjectSnapshot> {
    return invoke('open_scope', { path });
  }
  historyJump(applied: number): Promise<ApplyResult> {
    return invoke('history_jump', { applied });
  }
  undo(): Promise<ApplyResult> {
    return invoke('undo');
  }
  redo(): Promise<ApplyResult> {
    return invoke('redo');
  }
  snapshot(): Promise<ProjectSnapshot> {
    return invoke('get_project_snapshot');
  }
  liveUpdate(
    id: number,
    seq: number,
    commands: Command[],
    wantLayout: boolean,
    previewTime: number | null,
  ): Promise<LiveReply> {
    return invoke('live_update', { id, seq, commands, wantLayout, previewTime });
  }
  liveCommit(id: number, label: string, commands: Command[]): Promise<ApplyResult> {
    return invoke('live_commit', { id, label, commands });
  }
  liveCancel(id: number): Promise<void> {
    return invoke('live_cancel', { id });
  }
  previewAt(t: number | null): void {
    void invoke('preview_at', { time: t === null ? null : Math.round(t) });
  }

  async pickAndImport(): Promise<MediaAsset[]> {
    const picked = await open({
      multiple: true,
      filters: [
        {
          name: 'All Media',
          extensions: [
            'mp4',
            'm4v',
            'mov',
            'mkv',
            'webm',
            'avi',
            'ts',
            'mts',
            'm2ts',
            'flv',
            'wmv',
            '3gp',
            'ogv',
            'mpg',
            'mpeg',
            'm4a',
            'mp3',
            'wav',
            'flac',
            'ogg',
            'opus',
            'aac',
            'wma',
            'aiff',
            'aif',
            'mka',
            'png',
            'apng',
            'jpg',
            'jpeg',
            'jfif',
            'webp',
            'gif',
            'bmp',
            'tif',
            'tiff',
            'avif',
            'heic',
            'heif',
            'ico',
            'svg',
          ],
        },
        { name: 'All Files', extensions: ['*'] },
      ],
    });
    if (!picked) return [];
    return this.importFiles(Array.isArray(picked) ? picked : [picked]);
  }
  async importFolder(): Promise<MediaAsset[]> {
    const folder = await this.pickFolder('Import a folder');
    return folder ? this.importFiles([folder]) : [];
  }
  async importSequence(fps: Rational): Promise<MediaAsset | null> {
    const first = await this.pickFile('Choose the first picture', ['png', 'jpg', 'jpeg', 'tif', 'tiff', 'webp', 'bmp']);
    return first ? invoke<MediaAsset>('import_sequence', { first, fps }) : null;
  }
  checkMedia(): Promise<number> {
    return invoke('check_media');
  }
  ensureProxies(): Promise<void> {
    return invoke('ensure_proxies');
  }
  importFiles(files: File[] | string[]): Promise<MediaAsset[]> {
    const paths = files.filter((f): f is string => typeof f === 'string');
    if (!paths.length) return Promise.resolve([]);
    return invoke('import_media', { paths });
  }
  posterUrl(media: MediaAsset): string | null {
    return scheme('cl-media', `poster/${media.id}`);
  }
  fxThumbUrl(kind: 'effect' | 'transition' | 'filter' | 'animation', id: string): string | null {
    return scheme('cl-media', `fx/${kind}/${encodeURIComponent(id)}?v=4`);
  }

  projectCoverUrl(meta: ProjectMeta): string | null {
    if (!meta.cover && meta.clipCount === 0) return null;
    return scheme('cl-media', `cover/${meta.id}?v=${meta.modifiedMs}`);
  }
  async filmstrip(media: MediaAsset): Promise<Filmstrip | null> {
    if (media.kind === 'image' || media.kind === 'animatedImage') {
      const poster = this.posterUrl(media);
      if (!poster) return null;
      const h = 64;
      const w = Math.max(16, Math.round((h * (media.info.width || 16)) / (media.info.height || 9)));
      return { level: 3600, thumbWidth: w, thumbHeight: h, perSheet: 1, sheets: [poster] };
    }
    const f = await invoke<Filmstrip | null>('filmstrip', { mediaId: media.id });
    return f && { ...f, sheets: f.sheets.map((s) => scheme('cl-media', s)) };
  }
  async waveform(media: MediaAsset): Promise<Int8Array | null> {
    const r = await fetch(scheme('cl-media', `wave/${media.id}`));
    return r.ok ? new Int8Array(await r.arrayBuffer()) : null;
  }

  evaluate(t: number): Promise<FrameEval> {
    return invoke('evaluate_frame', { time: Math.round(t) });
  }
  previewConfigure(width: number, height: number, quality: Quality): void {
    void invoke('preview_configure', { width, height, quality });
  }
  seek(t: number, scrub: boolean): void {
    void invoke('seek', { time: Math.round(t), scrub });
  }
  play(rate: number): void {
    void invoke('play', { rate });
  }
  pause(at?: number): void {
    void invoke('pause', { at: at === undefined ? null : Math.round(at) });
  }
  setLoop(range: TimeRange | null): void {
    void invoke('set_loop', { range });
  }
  setCompare(x: number | null): void {
    void invoke('set_compare', { x });
  }
  renderRange(range: TimeRange): Promise<void> {
    return invoke('render_range', { range });
  }
  clearRendered(): Promise<void> {
    return invoke('clear_rendered');
  }
  renderedRanges(): Promise<RenderedRange[]> {
    return invoke('rendered_ranges');
  }
  onRenderedRanges(cb: (r: RenderedRange[]) => void): () => void {
    return this.on<RenderedRange[]>('rendered_ranges', cb);
  }
  makeSmooth(clip: string): Promise<boolean> {
    return invoke('make_smooth', { clip });
  }
  fitGrade(clip: string, t: number, goal: GradeGoal): Promise<FittedGrade> {
    return invoke('fit_grade', { clip, t, goal });
  }

  readonly frames: FrameSource = {
    subscribe: (onFrame) => {
      let stopped = false;
      let after = 0;
      // Single sequential long-poll pump avoids duplicate downloads of every
      // frame packet (two concurrent fetches with the same `after` both wake
      // up on notify_all and transfer the same 1-3 MB frame twice).
      const pump = async (): Promise<void> => {
        while (!stopped) {
          try {
            const r = await fetch(scheme('cl-frame', `next?after=${after}`));
            if (r.status === 204) continue;
            if (!r.ok) {
              await new Promise((res) => setTimeout(res, 50));
              continue;
            }
            const f = decodePacket(await r.arrayBuffer());
            if (f && f.seq > after) {
              after = f.seq;
              onFrame(f);
            }
          } catch {
            await new Promise((res) => setTimeout(res, 50));
          }
        }
      };
      void pump();
      return () => {
        stopped = true;
      };
    },
  };

  onClock(cb: (c: ClockSync) => void): () => void {
    let un: (() => void) | null = null;
    void listen<{ time: number; rate: number; playing: boolean }>('clock_sync', (e) =>
      cb({ ...e.payload, at: performance.now() }),
    ).then((u) => (un = u));
    return () => un?.();
  }
  onAutosave(cb: (s: AutosaveStatus) => void): () => void {
    return this.on<AutosaveStatus>('autosave_status', cb);
  }
  onProjectPatch(cb: (r: ApplyResult) => void): () => void {
    return this.on<ApplyResult>('project_patch', cb);
  }
  onErrorToast(cb: (msg: string) => void): () => void {
    return this.on<string>('error_toast', cb);
  }
  onReturnHome(cb: () => void): () => void {
    return this.on('return_home', cb);
  }
  onConfirmQuit(cb: () => void): () => void {
    return this.on('confirm_quit', cb);
  }
  quit(): void {
    void invoke('quit_app');
  }
  listFonts(): Promise<string[]> {
    return invoke('list_fonts');
  }
  fontCatalog(): Promise<FontInfo[]> {
    return invoke('font_catalog');
  }
  async importFonts(): Promise<string[]> {
    const picked = await open({
      multiple: true,
      title: 'Import fonts',
      filters: [{ name: 'Fonts', extensions: ['ttf', 'otf', 'ttc', 'otc', 'TTF', 'OTF'] }],
    });
    if (!picked) return [];
    return invoke('import_fonts', { paths: Array.isArray(picked) ? picked : [picked] });
  }
  reloadFonts(): Promise<number> {
    return invoke('reload_fonts');
  }
  fontUrl(userFile: string): string | null {
    return scheme('cl-media', `font/${userFile.split('/').map(encodeURIComponent).join('/')}`);
  }
  sfxUrl(file: string): string | null {
    return scheme('cl-media', file.split('/').map(encodeURIComponent).join('/'));
  }
  textLayout(source: TextSource, canvasW: number, canvasH: number): Promise<TextLayout> {
    return invoke('text_layout', { source, canvasW, canvasH });
  }
  stickerSize(stickerId: string): Promise<[number, number] | null> {
    return invoke('sticker_size', { stickerId });
  }

  getSettings(): Promise<AppSettings> {
    return invoke('get_settings');
  }
  setSettings(s: AppSettings): Promise<void> {
    return invoke('set_settings', { settings: s });
  }
  getKeymap(): Promise<Record<string, string[]>> {
    return invoke('get_keymap');
  }
  setKeymap(k: Record<string, string[]>): Promise<void> {
    return invoke('set_keymap', { keymap: k });
  }
  estimateExport(s: ExportSettings): Promise<number> {
    return invoke('estimate_export', { settings: s });
  }
  exportTarget(s: ExportSettings): Promise<ExportTarget> {
    return invoke('export_target', { settings: s });
  }
  exportCaps(): Promise<ExportCaps> {
    return invoke('export_caps');
  }
  enqueueExport(s: ExportSettings): Promise<ExportJob> {
    return invoke('enqueue_export', { settings: s });
  }
  exportJobs(): Promise<ExportJob[]> {
    return invoke('export_jobs');
  }
  exportAction(id: string, action: ExportAction): Promise<void> {
    return invoke('export_action', { id, action });
  }
  onExportJobs(cb: (jobs: ExportJob[]) => void): () => void {
    return this.on<ExportJob[]>('export_jobs', cb);
  }
  exportStill(t: number, o: StillOptions): Promise<string> {
    return invoke('export_still', { time: Math.round(t), options: o });
  }
  frameUrl(t: number, maxWidth: number): string | null {
    // The counter keeps an old picture of the same time from being reused after an edit.
    return scheme('cl-media', `frame/${Math.round(t)}/${maxWidth}?n=${++this.frameUrls}`);
  }
  parseCaptions(bytes: Uint8Array, ext: string): Promise<Captions> {
    return invoke('parse_captions', { bytes: [...bytes], ext });
  }
  readCaptions(path: string): Promise<Captions> {
    return invoke('read_captions', { path });
  }

  async exportCaptions(trackId: string | null, format: 'srt' | 'vtt' | 'lrc', path?: string): Promise<string> {
    let target = path ?? null;
    if (!target) {
      target = await save({
        title: 'Export captions',
        defaultPath: `captions.${format}`,
        filters: [{ name: format.toUpperCase(), extensions: [format] }],
      });
    }
    if (!target) return '';
    return invoke('export_captions', { trackId, format, path: target });
  }
  playbackStats(): Promise<PlaybackStatsSnapshot | null> {
    return invoke('playback_stats');
  }
  onMeters(cb: (m: MeterLevels) => void): () => void {
    return this.on<MeterLevels>('audio_meters', cb);
  }
  sourcePreview(mediaId: string | null): Promise<void> {
    return invoke('source_preview', { mediaId });
  }
  generateProxy(mediaId: string): void {
    void invoke('generate_proxy', { mediaId });
  }
  createMulticam(req: MulticamRequest): Promise<ApplyResult> {
    return invoke('create_multicam', { req });
  }
  splitAtScenes(clipId: string, sensitivity: number): Promise<SmartEdit> {
    return invoke('split_at_scenes', { clipId, sensitivity });
  }
  removeSilences(clipId: string, noiseDb: number, minSecs: number, padding: number): Promise<SmartEdit> {
    return invoke('remove_silences', { clipId, noiseDb, minSecs, padding });
  }
  duckToKeyframes(trackId: string): Promise<SmartEdit> {
    return invoke('duck_to_keyframes', { trackId });
  }
  setMulticamView(on: boolean): void {
    void invoke('set_multicam_view', { on });
  }
  analyzeMotion(mediaId: string): void {
    void invoke('analyze_motion', { mediaId });
  }
  onJobProgress(cb: (p: JobProgress) => void): () => void {
    return this.on<JobProgress>('job_progress', cb);
  }
  cancelJob(jobId: string): void {
    void invoke('cancel_job', { jobId });
  }
  listAdapters(): Promise<string[]> {
    return invoke('list_adapters');
  }
  listAudioDevices(): Promise<string[]> {
    return invoke('list_audio_devices');
  }
  listInputDevices(): Promise<string[]> {
    return invoke('list_input_devices');
  }
  setAudioDevice(name: string | null): Promise<void> {
    return invoke('set_audio_device', { name });
  }
  measureLoudness(clipId: string): Promise<number> {
    return invoke('measure_loudness', { clipId });
  }
  detectBeats(clipId: string, sensitivity: number): Promise<BeatResult> {
    return invoke('detect_beats', { clipId, sensitivity });
  }
  armRecording(on: boolean): Promise<void> {
    return invoke('arm_recording', { on });
  }
  startRecording(play: boolean): Promise<void> {
    return invoke('start_recording', { play });
  }
  stopRecording(replace: boolean): Promise<string | null> {
    return invoke('stop_recording', { replace });
  }
  relinkMedia(id: string, path: string): Promise<MediaAsset> {
    return invoke('relink_media', { id, path });
  }
  findRelinkCandidates(folder: string): Promise<RelinkCandidate[]> {
    return invoke('find_relink_candidates', { folder });
  }
  extractAudio(mediaId: string): Promise<MediaAsset> {
    return invoke('extract_audio', { mediaId });
  }
  async importLut(): Promise<CustomAsset | null> {
    const picked = await open({
      multiple: false,
      title: 'Import .cube LUT',
      filters: [{ name: '3D LUT', extensions: ['cube'] }],
    });
    if (!picked || Array.isArray(picked)) return null;
    return invoke('import_lut', { path: picked });
  }
  listCustomLuts(): Promise<CustomAsset[]> {
    return invoke('list_custom_luts');
  }
  async importStickers(): Promise<CustomAsset[]> {
    const picked = await open({
      multiple: true,
      title: 'Import stickers',
      filters: [{ name: 'Images', extensions: ['png', 'svg', 'gif', 'webp', 'jpg', 'jpeg', 'apng'] }],
    });
    if (!picked) return [];
    const paths = Array.isArray(picked) ? picked : [picked];
    return this.addStickers(paths);
  }
  async listCustomStickers(): Promise<CustomAsset[]> {
    const list = await invoke<CustomAsset[]>('list_custom_stickers');
    return list.map((a) => ({ ...a, path: scheme('cl-media', a.path) }));
  }
  async addStickers(paths: string[]): Promise<CustomAsset[]> {
    const list = await invoke<CustomAsset[]>('import_sticker', { paths });
    return list.map((a) => ({ ...a, path: scheme('cl-media', a.path) }));
  }
  deleteCustomAsset(id: string): Promise<void> {
    return invoke('delete_custom_asset', { id });
  }
  library(): Promise<unknown> {
    return invoke('library');
  }
  setLibrary(value: unknown): Promise<void> {
    return invoke('set_library', { value });
  }
  async exportPresets(name: string, presets: unknown): Promise<string | null> {
    const path = await save({
      title: 'Export presets',
      defaultPath: `${name}.flpreset`,
      filters: [{ name: 'Flickline presets', extensions: ['flpreset'] }],
    });
    return path ? invoke<string>('export_presets', { path, presets }) : null;
  }
  async importPresets(): Promise<unknown> {
    const path = await this.pickFile('Flickline presets', ['flpreset']);
    return path ? invoke<unknown>('read_presets', { path }) : null;
  }
  sampleSourceColor(clip: string, t: number, x: number, y: number): Promise<[number, number, number] | null> {
    return invoke('sample_source_color', { clip, t, x, y });
  }
  cacheSizeBytes(): Promise<number> {
    return invoke('cache_size_bytes');
  }
  clearCache(): Promise<number> {
    return invoke('clear_cache');
  }
  setCover(frameTime: number | null, imagePath: string | null): Promise<string> {
    return invoke('set_cover', { frameTime, imagePath });
  }
  async pickFolder(title = 'Choose folder'): Promise<string | null> {
    const picked = await open({ directory: true, multiple: false, title });
    return typeof picked === 'string' ? picked : null;
  }
  async pickFile(title: string, extensions: string[]): Promise<string | null> {
    const picked = await open({ multiple: false, title, filters: [{ name: title, extensions }] });
    return typeof picked === 'string' ? picked : null;
  }
  async saveText(title: string, name: string, text: string): Promise<string | null> {
    const ext = name.split('.').pop() ?? 'txt';
    const path = await save({ title, defaultPath: name, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
    if (!path) return null;
    await invoke('write_text', { path, text });
    return path;
  }
  async openText(title: string, extensions: string[]): Promise<string | null> {
    const path = await this.pickFile(title, extensions);
    return path ? invoke<string>('read_text', { path }) : null;
  }
  openPath(path: string): Promise<void> {
    return invoke('open_path', { path });
  }
  openUrl(url: string): Promise<void> {
    return invoke('open_url', { url });
  }
  revealInFolder(path: string): Promise<void> {
    return invoke('reveal_in_folder', { path });
  }
  appVersion(): Promise<string> {
    return invoke('app_version');
  }
  checkForUpdates(): Promise<UpdateInfo> {
    return invoke('check_for_updates');
  }
  updateInstallKind(): Promise<UpdateInstallKind> {
    return invoke('update_install_kind');
  }
  installUpdate(onProgress: (p: UpdateProgress) => void): Promise<void> {
    const channel = new Channel<UpdateProgress>();
    channel.onmessage = onProgress;
    return invoke('install_update', { onProgress: channel });
  }
}
