// What the export dialog holds, its presets, and the settings made from it.
import { t } from '../../core/i18n';
import type {
  AnimationFormat,
  AudioFormat,
  Bitrate,
  Container,
  EncodeSpeed,
  ExportCaps,
  ExportSettings,
  FrameFit,
  ImageFormat,
  Rational,
  Resolution,
  SubtitleMode,
  TimeRange,
  VideoCodec,
} from '../../core/ipc/model';

export type Kind = 'video' | 'audio' | 'animation' | 'images';
export type RateKind = Bitrate['type'];

export interface Form {
  kind: Kind;
  /** `project`: the canvas as it is; `custom`: `width` × `height`. */
  size: Resolution | 'project' | 'custom';
  width: number;
  height: number;
  fit: FrameFit;
  /** `num/den`, or `project`. */
  fps: string;
  container: Container;
  codec: VideoCodec;
  rate: RateKind;
  kbps: number;
  cbr: boolean;
  crf: number;
  mb: number;
  encoder: string;
  speed: EncodeSpeed;
  /** Seconds; 0 = the encoder decides. */
  keySecs: number;
  tenBit: boolean;
  alpha: boolean;
  sound: boolean;
  audio: AudioFormat;
  audioKbps: number;
  sampleRate: number;
  mono: boolean;
  animation: AnimationFormat;
  animWidth: number;
  animFps: number;
  once: boolean;
  dither: boolean;
  image: ImageFormat;
  subtitles: SubtitleMode;
  burnCaptions: boolean;
  chapters: boolean;
  title: string;
  author: string;
  comment: string;
}

export const DEFAULT: Form = {
  kind: 'video',
  size: '1080p',
  width: 1920,
  height: 1080,
  fit: 'contain',
  fps: 'project',
  container: 'mp4',
  codec: 'h264',
  rate: 'recommended',
  kbps: 12000,
  cbr: false,
  crf: 20,
  mb: 50,
  encoder: '',
  speed: 'balanced',
  keySecs: 0,
  tenBit: false,
  alpha: false,
  sound: true,
  audio: 'aac',
  audioKbps: 192,
  sampleRate: 48000,
  mono: false,
  animation: 'gif',
  animWidth: 480,
  animFps: 15,
  once: false,
  dither: true,
  image: 'png',
  subtitles: 'none',
  burnCaptions: true,
  chapters: false,
  title: '',
  author: '',
  comment: '',
};

/** What a preset sets; the rest of the form goes back to its default. */
export interface ExportPreset {
  id: string;
  name: string;
  form: Partial<Form>;
}

const size = (width: number, height: number): Partial<Form> => ({ size: 'custom', width, height });

export const PRESETS: ExportPreset[] = [
  { id: 'default', name: t('Same shape as the project, 1080p'), form: {} },
  { id: 'youtube-1080', name: t('YouTube 1080p'), form: { ...size(1920, 1080), rate: 'higher', audioKbps: 320 } },
  { id: 'youtube-4k', name: t('YouTube 4K'), form: { ...size(3840, 2160), rate: 'higher', audioKbps: 320 } },
  { id: 'vertical', name: t('TikTok, Reels, Shorts (9:16)'), form: { ...size(1080, 1920), fit: 'cover' } },
  { id: 'insta-portrait', name: t('Instagram portrait (4:5)'), form: { ...size(1080, 1350), fit: 'cover' } },
  { id: 'insta-square', name: t('Instagram square (1:1)'), form: { ...size(1080, 1080), fit: 'cover' } },
  { id: 'x', name: 'X', form: { ...size(1280, 720), rate: 'custom', kbps: 6000 } },
  { id: 'whatsapp', name: t('WhatsApp (16 MB)'), form: { size: '480p', rate: 'targetSize', mb: 15.5, audioKbps: 96 } },
  {
    id: 'archive',
    name: t('Archive, ProRes 422 HQ'),
    form: { size: 'project', container: 'mov', codec: 'prores', audio: 'wav24' },
  },
  { id: 'web-vp9', name: t('Web, VP9'), form: { container: 'webm', codec: 'vp9', audio: 'opus', audioKbps: 128 } },
  { id: 'web-av1', name: t('Web, AV1'), form: { container: 'webm', codec: 'av1', audio: 'opus', audioKbps: 128 } },
  { id: 'podcast', name: t('Sound only, MP3'), form: { kind: 'audio', audio: 'mp3', audioKbps: 192 } },
  { id: 'gif', name: t('Animated GIF'), form: { kind: 'animation' } },
];

export const CODEC_NAMES: Record<VideoCodec, string> = {
  h264: 'H.264',
  hevc: t('HEVC (H.265)'),
  av1: 'AV1',
  prores: 'ProRes',
  vp9: 'VP9',
};
export const AUDIO_NAMES: Record<AudioFormat, string> = {
  aac: 'AAC',
  mp3: 'MP3',
  wav: 'WAV, 16 bit',
  wav24: 'WAV, 24 bit',
  flac: 'FLAC',
  opus: 'Opus',
};
export const ANIMATION_NAMES: Record<AnimationFormat, string> = { gif: 'GIF', webp: 'WebP', apng: t('PNG (APNG)') };

/** The picks a computer can really export: a change of one may change those that depend on it. */
export function settle(f: Form, caps: ExportCaps): Form {
  const out = { ...f };
  if (f.kind === 'audio') {
    if (!caps.audio.includes(f.audio)) out.audio = caps.audio[0] ?? 'wav';
    return out;
  }
  if (f.kind === 'animation') {
    if (!caps.animations.includes(f.animation)) out.animation = caps.animations[0] ?? 'gif';
    return out;
  }
  if (f.kind !== 'video') return out;
  const box = caps.containers.find((c) => c.container === f.container) ?? caps.containers[0];
  if (!box) return out;
  out.container = box.container;
  if (!box.codecs.includes(f.codec)) out.codec = box.codecs[0] ?? 'h264';
  if (!box.audio.includes(f.audio)) out.audio = box.audio[0] ?? 'aac';
  const codec = caps.codecs.find((c) => c.codec === out.codec);
  if (!codec?.encoders.includes(f.encoder)) out.encoder = '';
  if (!codec?.alpha.includes(out.container)) out.alpha = false;
  if (!codec?.tenBit) out.tenBit = false;
  if (out.codec === 'prores') out.rate = 'recommended';
  return out;
}

export const FPS: [string, string][] = [
  ['24000/1001', '23.976'],
  ['24/1', '24'],
  ['25/1', '25'],
  ['30000/1001', '29.97'],
  ['30/1', '30'],
  ['50/1', '50'],
  ['60000/1001', '59.94'],
  ['60/1', '60'],
];

export const fpsName = (r: Rational): string => (r.num / r.den).toFixed(3).replace(/\.?0+$/, '');

export interface Target {
  name: string;
  folder: string;
  range: TimeRange | null;
  canvas: { width: number; height: number };
  fps: Rational;
  hwEncode: boolean;
}

/** Digital sizes must be even and in reach of the encoders. */
export const evenSize = (v: number): number =>
  Math.floor(Math.min(8192, Math.max(16, Number.isFinite(v) ? v : 16)) / 2) * 2;

export function toSettings(f: Form, t: Target): ExportSettings {
  const [num, den] = f.fps.split('/').map(Number);
  const fps = f.fps === 'project' || !num || !den ? t.fps : { num, den };
  const px: [number, number] | null =
    f.size === 'project'
      ? [evenSize(t.canvas.width), evenSize(t.canvas.height)]
      : f.size === 'custom'
        ? [evenSize(f.width), evenSize(f.height)]
        : null;
  const resolution: Resolution = f.size === 'project' || f.size === 'custom' ? '1080p' : f.size;
  const bitrate: Bitrate =
    f.rate === 'custom'
      ? { type: 'custom', kbps: Math.max(100, Math.round(f.kbps)), mode: f.cbr ? 'cbr' : 'vbr' }
      : f.rate === 'quality'
        ? { type: 'quality', crf: Math.round(f.crf) }
        : f.rate === 'targetSize'
          ? { type: 'targetSize', mb: Math.max(0.1, f.mb) }
          : { type: f.rate };
  const audio = { format: f.audio, sampleRate: f.sampleRate, bitrateKbps: f.audioKbps, mono: f.mono };
  const video = f.kind === 'video';
  return {
    name: t.name,
    folder: t.folder,
    video: video
      ? {
          resolution,
          bitrate,
          codec: f.codec,
          container: f.container,
          fps,
          size: px,
          fit: f.fit,
          encoder: f.encoder || null,
          speed: f.speed,
          keySecs: f.keySecs > 0 ? f.keySecs : null,
          tenBit: f.tenBit,
          alpha: f.alpha,
        }
      : null,
    audio: f.kind === 'audio' || (video && f.sound) ? audio : null,
    gif:
      f.kind === 'animation'
        ? {
            width: evenSize(f.animWidth),
            fps: f.animFps,
            format: f.animation,
            once: f.once,
            noDither: !f.dither,
            alpha: f.alpha,
          }
        : null,
    images: f.kind === 'images' ? { format: f.image, resolution, fps, alpha: f.alpha && f.image !== 'jpeg' } : null,
    range: t.range,
    hwEncode: t.hwEncode,
    overwrite: false,
    subtitles: video ? f.subtitles : 'none',
    noBurnedCaptions: !f.burnCaptions,
    chapters: video && f.chapters,
    tags: { title: f.title.trim(), author: f.author.trim(), comment: f.comment.trim() },
  };
}
