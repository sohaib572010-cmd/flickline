// Making new clips of every kind. Nothing here touches the project.
import { catalog } from './catalog';
import { editing } from './editingPrefs';
import type {
  AttrMask,
  Clip,
  ClipKind,
  Color,
  MediaAsset,
  ShapeKind,
  TimeRange,
  Transition,
  VisualProps,
} from './ipc/model';
import { DEFAULT_BUBBLE } from './scene';
import { fps } from './store/project';
import { frameDuration, secondsToFlicks } from './time';
import { t } from './i18n';
import { uuidv7 } from './util';

export function newClip(name: string, duration: number, kind: ClipKind): Clip {
  return {
    id: uuidv7(),
    name,
    start: 0,
    duration: Math.max(Math.round(duration), frameDuration(fps())),
    enabled: true,
    kind,
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
}

const visual = (scale = 1): VisualProps => ({
  position: { base: { x: 0, y: 0 } },
  scale: { base: { x: scale, y: scale } },
  uniformScale: true,
  rotation: { base: 0 },
  opacity: { base: 1 },
  blendMode: 'normal',
  crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
  flipH: false,
  flipV: false,
  rotate90: 0,
});

// ---------------------------------------------------------------- texts

export const defaultTextKind = (content: string): ClipKind => {
  const preset = catalog.textPresets[0];
  return {
    type: 'text',
    content,
    // New texts wrap inside the picture; a preset brings its look along.
    style: preset ? { ...preset.style, presetId: null, wrapWidth: 0.9 } : (undefined as never),
    visual: visual(),
    animation: { in: null, out: null, combo: null, loop: null },
    bubble: null,
    bubbleStyle: { ...DEFAULT_BUBBLE },
    spans: [],
    effects: [],
  };
};

/** A new text with the look of a preset. */
export function presetTextKind(content: string, presetId: string): ClipKind {
  const kind = defaultTextKind(content);
  const p = catalog.textPresets.find((x) => x.id === presetId);
  if (kind.type === 'text' && p) kind.style = { ...p.style, presetId: p.id, wrapWidth: 0.9 };
  return kind;
}

const firstLine = (s: string): string => (s.split('\n')[0] ?? '').slice(0, 32);

export const textClip = (content = t('Default text'), kind?: ClipKind): Clip =>
  newClip(firstLine(content), secondsToFlicks(3), kind ?? defaultTextKind(content));

/** All layers of a text template, with their time in it. */
export function templateClips(id: string): { name: string; clips: { at: number; clip: Clip }[] } | null {
  const tpl = catalog.templates.find((x) => x.id === id);
  if (!tpl) return null;
  const clips = tpl.layers.map((l) => {
    const kind = presetTextKind(l.text, l.preset);
    if (kind.type === 'text') {
      kind.style = { ...kind.style, fontSize: l.fontSize };
      kind.visual = { ...kind.visual, position: { base: l.position } };
      kind.animation = {
        ...kind.animation,
        in: l.animIn ? { presetId: l.animIn, duration: 600_000_000 } : null,
        out: l.animOut ? { presetId: l.animOut, duration: 400_000_000 } : null,
      };
    }
    return { at: secondsToFlicks(l.start), clip: newClip(firstLine(l.text), secondsToFlicks(l.duration), kind) };
  });
  return { name: tpl.name, clips };
}

// ---------------------------------------------------------------- media

export function emptyAdjust(): Extract<ClipKind, { type: 'media' }>['adjustment'] {
  const z = { base: 0 };
  const hsl = { hue: 0, saturation: 0, lightness: 0 };
  const w = { x: 0, y: 0, luma: 0 };
  return {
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
    wheels: { lift: w, gamma: w, gain: w, offset: w },
  };
}

/** How long new media lasts on the timeline; stills have no length of their own. */
export const mediaDuration = (a: MediaAsset): number =>
  a.kind === 'image' || a.info.duration <= 0
    ? Math.round(secondsToFlicks(editing().imageDurationMs / 1000))
    : a.info.duration;

/** A clip of a file, of `part` only if there is one. */
export const newMediaClip = (
  a: MediaAsset,
  part: TimeRange | null = null,
  tracks: 'both' | 'video' | 'audio' = 'both',
): Clip =>
  newClip(a.name, part?.duration ?? mediaDuration(a), {
    type: 'media',
    media: a.id,
    sourceIn: part?.start ?? 0,
    speed: { type: 'constant', rate: 1, preservePitch: true },
    reversed: false,
    freeze: null,
    visual: visual(),
    audio: {
      volumeDb: { base: 0 },
      pan: { base: 0 },
      fadeIn: 0,
      fadeOut: 0,
      normalize: null,
      measuredLufs: null,
      voiceFx: null,
      beats: [],
      muted: tracks === 'video',
    },
    effects: [],
    filter: null,
    adjustment: emptyAdjust(),
    mask: null,
    chromaKey: null,
    animation: { in: null, out: null, combo: null, loop: null },
    frameBlend: false,
    audioOnly: tracks === 'audio' && a.kind !== 'audio',
  });

/** A clip of the same kind as nothing has been done to it, to take attributes back from. */
export function pristine(c: Clip): Clip {
  const k = c.kind;
  if (k.type === 'text') return textClip(k.content);
  if (k.type === 'sticker') return stickerClip(k.stickerId);
  if (k.type === 'shape') return shapeClip('rectangle');
  return newMediaClip({ id: '', name: '', kind: 'image', info: { duration: 0 } } as MediaAsset);
}

// ---------------------------------------------------------------- looks

export function stickerClip(stickerId: string): Clip {
  const st = catalog.stickers.find((s) => s.id === stickerId);
  const anim = st?.animation ?? null;
  return newClip(st?.glyph ?? t('Sticker'), secondsToFlicks(3), {
    type: 'sticker',
    stickerId,
    media: null,
    visual: visual(0.6),
    animation: {
      in: null,
      out: null,
      combo: anim ? { presetId: anim, duration: secondsToFlicks(1.2) } : null,
      loop: null,
    },
  });
}

const WHITE: Color = { r: 1, g: 1, b: 1, a: 1 };

/** Fills and shapes of the panel: id → what it starts as. */
export const SHAPES: { id: string; name: string; shape: ShapeKind; points?: number; corner?: number }[] = [
  { id: 'rectangle', name: t('Rectangle'), shape: 'rectangle' },
  { id: 'rounded', name: t('Rounded'), shape: 'rectangle', corner: 0.4 },
  { id: 'ellipse', name: t('Circle'), shape: 'ellipse' },
  { id: 'triangle', name: t('Triangle'), shape: 'triangle' },
  { id: 'hexagon', name: t('Polygon'), shape: 'polygon', points: 6 },
  { id: 'star', name: t('Star'), shape: 'star', points: 5 },
  { id: 'heart', name: t('Heart'), shape: 'heart' },
  { id: 'line', name: t('Line'), shape: 'line' },
  { id: 'arrow', name: t('Arrow'), shape: 'arrow' },
  { id: 'solid', name: t('Solid color'), shape: 'background' },
  { id: 'gradient', name: t('Gradient'), shape: 'background' },
];

/** `id` is one of `SHAPES`. */
export function shapeClip(id: string): Clip {
  const s: Partial<(typeof SHAPES)[number]> & { name: string; shape: ShapeKind } = SHAPES.find((x) => x.id === id) ?? {
    name: t('Rectangle'),
    shape: 'rectangle',
  };
  const flat = s.shape === 'line' || s.shape === 'arrow';
  const kind: Extract<ClipKind, { type: 'shape' }> = {
    type: 'shape',
    shape: s.shape,
    size: flat ? { x: 480, y: 90 } : { x: 320, y: 320 },
    fill:
      id === 'gradient'
        ? {
            type: 'gradient',
            stops: [
              { pos: 0, color: { r: 0.09, g: 0.75, b: 0.8, a: 1 } },
              { pos: 1, color: { r: 0.42, g: 0.2, b: 0.85, a: 1 } },
            ],
            angle: 45,
            radial: false,
          }
        : { type: 'solid', color: id === 'solid' ? { r: 0.12, g: 0.14, b: 0.18, a: 1 } : WHITE },
    stroke: { enabled: false, color: { r: 0, g: 0, b: 0, a: 1 }, width: 8 },
    corner: s.corner ?? 0,
    points: s.points ?? 5,
    inner: 0.5,
    visual: visual(),
    animation: { in: null, out: null, combo: null, loop: null },
    mask: null,
  };
  return newClip(s.name, secondsToFlicks(s.shape === 'background' ? 5 : 3), kind);
}

export function effectClip(effectId: string): Clip {
  const def = catalog.effects.find((e) => e.id === effectId);
  return newClip(def?.name ?? effectId, secondsToFlicks(def?.defaultDuration ?? 3), {
    type: 'effect',
    effect: { effectId, enabled: true, params: {}, colors: {} },
  });
}

export const filterClip = (filterId: string): Clip =>
  newClip(catalog.filters.find((e) => e.id === filterId)?.name ?? filterId, secondsToFlicks(3), {
    type: 'filter',
    filter: { filterId, intensity: { base: 1 } },
  });

export const adjustmentClip = (): Clip =>
  newClip(t('Adjustment'), secondsToFlicks(5), { type: 'adjustment', adjustment: emptyAdjust() });

export const newTransition = (kindId: string): Transition => ({
  kindId,
  duration: Math.max(frameDuration(fps()), Math.round(secondsToFlicks(editing().transitionDurationMs / 1000))),
  ease: 'linear',
  params: {},
});

/** Every attribute group switched to `on`. */
export const attrMask = (on: boolean): AttrMask => ({
  transform: on,
  blend: on,
  mask: on,
  adjustment: on,
  filter: on,
  effects: on,
  animation: on,
  speed: on,
  audio: on,
  textStyle: on,
});
