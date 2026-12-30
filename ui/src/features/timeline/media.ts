// Thumbnails and waveforms of media, loaded when a clip first shows them.
import { api } from '../../core/ipc';
import type { Filmstrip } from '../../core/ipc/backend';
import { project } from '../../core/store/project';

export interface Strip {
  strip: Filmstrip;
  images: HTMLImageElement[];
}

const strips = new Map<string, Strip | null>();
const waves = new Map<string, Int8Array | null>();
let changed = (): void => undefined;

/** Called whenever a picture or waveform arrives. */
export function onVisuals(f: () => void): void {
  changed = f;
}

/** Media is known by its file as well: a relinked asset is read again. */
const keyOf = (id: string): string => `${id}|${project.media[id]?.path ?? ''}|${project.media[id]?.status ?? ''}`;

export function filmstripOf(id: string): Strip | null {
  const key = keyOf(id);
  const v = strips.get(key);
  if (v !== undefined) return v;
  const m = project.media[id];
  if (!m || (m.kind !== 'video' && m.kind !== 'image' && m.kind !== 'animatedImage')) return null;
  strips.set(key, null);
  void api()
    .filmstrip(m)
    .then((strip) => {
      if (!strip) return;
      const images = strip.sheets.map((src) => {
        const img = new Image();
        img.onload = () => changed();
        img.src = src;
        return img;
      });
      strips.set(key, { strip, images });
      changed();
    })
    .catch(() => undefined);
  return null;
}

export function waveOf(id: string): Int8Array | null {
  const key = keyOf(id);
  const v = waves.get(key);
  if (v !== undefined) return v;
  const m = project.media[id];
  if (!m?.info.hasAudio) return null;
  waves.set(key, null);
  void api()
    .waveform(m)
    .then((w) => {
      if (!w) return;
      waves.set(key, w);
      changed();
    })
    .catch(() => undefined);
  return null;
}
