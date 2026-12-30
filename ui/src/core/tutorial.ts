// A short film that explains itself, made of things that come with the program.
import { run } from './actions';
import { catalog } from './catalog';
import { effectClip, newTransition, presetTextKind, shapeClip, stickerClip, textClip } from './clips';
import type { Clip, Color, Command, TrackTarget } from './ipc/model';
import { t } from './i18n';
import { secondsToFlicks } from './time';

const SCENE = 6;

const rgb = (hex: string): Color => {
  const n = parseInt(hex, 16);
  const c = (s: number): number => ((n >> s) & 255) / 255;
  return { r: c(16), g: c(8), b: c(0), a: 1 };
};

interface Scene {
  title: string;
  text: string;
  colors: [string, string];
  sticker?: { glyph: string; x: number; y: number };
}

const scenes = (): Scene[] => [
  {
    title: t('Welcome to Flickline'),
    text: t('Press Space to play and stop.\nEverything you see here can be changed.'),
    colors: ['0e7c86', '1b2a6b'],
    sticker: { glyph: '👋', x: 0, y: -0.62 },
  },
  {
    title: t('Change a text'),
    text: t('Click a text twice in the player and type.\nDrag it to move it, pull a corner to resize it.'),
    colors: ['7a2f8f', '2a1a5e'],
  },
  {
    title: t('Cut'),
    text: t('Put the playhead where you want the cut and press Ctrl+B.\nDrag the edge of a clip to make it shorter.'),
    colors: ['a8432f', '4a1d3f'],
    sticker: { glyph: '⚡', x: 0, y: -0.62 },
  },
  {
    title: t('Add something'),
    text: t(
      'Choose a sticker, an effect or a transition on the left\nand drag it to the timeline or into the picture.',
    ),
    colors: ['1f7a4d', '12324a'],
    sticker: { glyph: '🎉', x: 0, y: -0.62 },
  },
  {
    title: t('Finished?'),
    text: t('Press Export at the top to make a video file.\nHave fun!'),
    colors: ['b07a1c', '7a2434'],
    sticker: { glyph: '🎬', x: 0, y: -0.62 },
  },
];

const placed = (c: Clip, y: number, fontSize: number, anim: string, delay: number): { at: number; clip: Clip } => {
  if (c.kind.type === 'text') {
    c.kind.style = { ...c.kind.style, fontSize };
    c.kind.visual = { ...c.kind.visual, position: { base: { x: 0, y } } };
    c.kind.animation = { ...c.kind.animation, in: { presetId: anim, duration: secondsToFlicks(0.6) } };
  }
  return { at: delay, clip: c };
};

/** Fills the open, empty project. */
export async function fillTutorial(): Promise<boolean> {
  const commands: Command[] = [];
  const put = (at: number, track: TrackTarget, clip: Clip): void => {
    commands.push({ type: 'insertClips', at: Math.round(at), track, clips: [clip], mode: 'auto' });
  };
  const list = scenes();
  // In one piece, so that the transitions have both of their clips.
  const backs = list.map((s, i) => {
    const back = shapeClip('gradient');
    back.name = s.title;
    back.duration = secondsToFlicks(SCENE);
    if (back.kind.type === 'shape' && back.kind.fill?.type === 'gradient')
      back.kind.fill = {
        type: 'gradient',
        stops: s.colors.map((c, k) => ({ pos: k, color: rgb(c) })),
        angle: 45,
        radial: false,
      };
    if (i < list.length - 1) back.transitionOut = newTransition(i % 2 ? 'tr.circleopen' : 'tr.pushleft');
    return back;
  });
  commands.push({ type: 'insertClips', at: 0, track: { type: 'main' }, clips: backs, mode: 'auto' });
  list.forEach((s, i) => {
    const t0 = secondsToFlicks(i * SCENE);
    const title = textClip(s.title, presetTextKind(s.title, 'text.headline.heavy'));
    const text = textClip(s.text, presetTextKind(s.text, 'text.solid.snow'));
    for (const { at, clip } of [
      placed(title, -0.15, 120, 'textSpring', secondsToFlicks(0.4)),
      placed(text, 0.32, 52, 'textFade', secondsToFlicks(1)),
    ]) {
      clip.duration = secondsToFlicks(SCENE - 0.5) - at;
      put(t0 + at, { type: 'auto' }, clip);
    }
    if (s.sticker) {
      const id = catalog.stickers.find((x) => x.glyph === s.sticker?.glyph)?.id;
      if (id) {
        const st = stickerClip(id);
        st.duration = secondsToFlicks(SCENE - 1);
        if (st.kind.type === 'sticker')
          st.kind.visual = {
            ...st.kind.visual,
            position: { base: { x: s.sticker.x, y: s.sticker.y } },
            scale: { base: { x: 0.35, y: 0.35 } },
          };
        put(t0 + secondsToFlicks(0.5), { type: 'auto' }, st);
      }
    }
  });
  const party = effectClip('fx.confetti');
  party.duration = secondsToFlicks(4);
  put(secondsToFlicks(3 * SCENE + 1), { type: 'auto' }, party);
  return run({ type: 'batch', label: t('Tutorial'), commands });
}
