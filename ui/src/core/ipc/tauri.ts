// Tauri backend: commands via `invoke`, events via `listen`, preview frames
// via the `cl-frame://` custom URI scheme (ADR-0007), thumbnails and
// waveforms via `cl-media://`.
import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type {
  AutosaveStatus,
  Backend,
  BeatResult,
  ClockSync,
  CustomAsset,
  Filmstrip,
  FontInfo,
  FrameSource,
  JobProgress,
  MulticamRequest,
  SmartEdit,
  MeterLevels,
  PlaybackStatsSnapshot,
  PreviewFrame,
  Quality,
  RelinkCandidate,
  UpdateInfo,
  UpdateInstallKind,
  UpdateProgress,
  WindowControls,
} from './backend';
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

  readonly window: WindowControls = {
    minimize: () => void getCurrentWindow().minimize(),
    toggleMaximize: () => void getCurrentWindow().toggleMaximize(),
    close: () => void getCurrentWindow().close(),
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
  undo(): Promise<ApplyResult> {
    return invoke('undo');
  }
  redo(): Promise<ApplyResult> {
    return invoke('redo');
  }
  snapshot(): Promise<Project> {
    return invoke('get_project_snapshot');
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
  filmstrip(media: MediaAsset): Promise<Filmstrip | null> {
    if (media.kind === 'image' || media.kind === 'animatedImage') {
      const poster = this.posterUrl(media);
      if (!poster) return Promise.resolve(null);
      const h = 64;
      const w = Math.max(16, Math.round((h * (media.info.width || 16)) / (media.info.height || 9)));
      return Promise.resolve({ level: 3600, thumbWidth: w, thumbHeight: h, perSheet: 1, sheets: [poster] });
    }
    return invoke('filmstrip', { mediaId: media.id });
  }
  async waveform(media: MediaAsset): Promise<Int8Array | null> {
    const r = await fetch(scheme('cl-media', `wave/${media.id}/0`));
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
    let un: (() => void) | null = null;
    void listen<AutosaveStatus>('autosave_status', (e) => cb(e.payload)).then((u) => (un = u));
    return () => un?.();
  }
  onProjectPatch(cb: (r: ApplyResult) => void): () => void {
    let un: (() => void) | null = null;
    void listen<ApplyResult>('project_patch', (e) => cb(e.payload)).then((u) => (un = u));
    return () => un?.();
  }
  onErrorToast(cb: (msg: string) => void): () => void {
    let un: (() => void) | null = null;
    void listen<string>('error_toast', (e) => cb(e.payload)).then((u) => (un = u));
    return () => un?.();
  }
  onReturnHome(cb: () => void): () => void {
    let un: (() => void) | null = null;
    void listen('return_home', () => cb()).then((u) => (un = u));
    return () => un?.();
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
  measureText(content: string, style: TextStyle, canvasW: number, canvasH: number): Promise<[number, number] | null> {
    return invoke<[number, number]>('measure_text', { content, style, canvasW, canvasH });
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
  async startExport(s: ExportSettings, onProgress: (p: Progress) => void): Promise<ExportResult> {
    const un = await listen<Progress>('export_progress', (e) => onProgress(e.payload));
    try {
      return await invoke<ExportResult>('start_export', { settings: s });
    } finally {
      un();
    }
  }
  cancelExport(): Promise<void> {
    return invoke('cancel_export');
  }
  exportFrame(t: number): Promise<string> {
    return invoke('export_frame', { time: t });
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
    let un: (() => void) | null = null;
    void listen<MeterLevels>('audio_meters', (e) => cb(e.payload)).then((u) => (un = u));
    return () => un?.();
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
  setMulticamView(on: boolean): void {
    void invoke('set_multicam_view', { on });
  }
  analyzeMotion(mediaId: string): void {
    void invoke('analyze_motion', { mediaId });
  }
  onJobProgress(cb: (p: JobProgress) => void): () => void {
    let un: (() => void) | null = null;
    void listen<JobProgress>('job_progress', (e) => cb(e.payload)).then((u) => (un = u));
    return () => un?.();
  }
  cancelJob(jobId: string): void {
    void invoke('cancel_job', { jobId });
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
  startRecording(): Promise<void> {
    return invoke('start_recording');
  }
  stopRecording(at: number): Promise<string | null> {
    return invoke('stop_recording', { at });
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
    const list = await invoke<CustomAsset[]>('import_sticker', { paths });
    return list.map((a) => ({ ...a, path: scheme('cl-media', a.path) }));
  }
  async listCustomStickers(): Promise<CustomAsset[]> {
    const list = await invoke<CustomAsset[]>('list_custom_stickers');
    return list.map((a) => ({ ...a, path: scheme('cl-media', a.path) }));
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
