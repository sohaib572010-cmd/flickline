// The timeline's context menus.
import { askText } from '../../components/Prompt';
import type { MenuItem } from '../../components/Controls';
import * as A from '../../core/actions';
import { syncOffset } from '../../core/avsync';
import { runCommand, shortcutLabel } from '../../core/commands/registry';
import { EASE_PRESETS, interpFromKey } from '../../core/easing';
import type { Command } from '../../core/ipc/model';
import { saveClipPreset, saveTemplate, templateClips } from '../../core/savePreset';
import { animatedProps, setAnimAll, setPropAll } from '../../core/props';
import { canJoin } from '../../core/scope';
import { playhead } from '../../core/store/playback';
import { clipsOf, project, type ClipState } from '../../core/store/project';
import { setUi, toast, ui, type KeyRef } from '../../core/store/ui';
import { MAX_TRACK_H, trackHeight } from './geometry';
import { LABEL_COLORS } from './labels';
import { editMarker, listMarkers } from './MarkerDialog';
import { t, t as tr } from '../../core/i18n';
import { onFrame } from './view';

export const cmd = (label: string, id: string, disabled = false): MenuItem => ({
  label,
  shortcut: shortcutLabel(id),
  disabled,
  action: () => void runCommand(id),
});
const SEP: MenuItem = { separator: true };

async function askNumber(
  title: string,
  value: number,
  label: string,
  min: number,
  max: number,
): Promise<number | null> {
  const s = await askText(title, String(value), { label, ok: 'OK' });
  if (s === null) return null;
  const n = Number(s.replace(',', '.'));
  if (!Number.isFinite(n) || n < min || n > max) {
    toast(t('Enter a number from {min} to {max}', { min, max }), 'error');
    return null;
  }
  return n;
}

const labelMenu = (current: string | null | undefined): MenuItem[] => [
  { label: t('None'), checked: !current, action: () => void A.setLabel(null) },
  ...LABEL_COLORS.map((c) => ({
    label: c.name,
    checked: current === c.value,
    action: () => void A.setLabel(c.value),
  })),
  SEP,
  { label: t('Select all with this label'), disabled: !current, action: () => current && A.selectLabel(current) },
];

async function replaceClip(): Promise<void> {
  const c = A.selectedClips()[0];
  const m = c && (await A.pickAndImportMedia())[0];
  if (m) await A.run({ type: 'replaceClipMedia', clip: c.id, media: m.id });
}

export async function renameClip(): Promise<void> {
  const c = A.selectedClips()[0];
  if (!c) return;
  const name = await askText(t('Rename clip'), c.name, { ok: t('Rename') });
  if (name?.trim()) await A.renameClips(name.trim());
}

const toggleLanes = (c: ClipState): void =>
  setUi('expanded', ui.expanded.includes(c.id) ? ui.expanded.filter((id) => id !== c.id) : [...ui.expanded, c.id]);

export function clipMenu(c: ClipState): MenuItem[] {
  const media = c.kind.type === 'media' ? c.kind : null;
  const hasAudio = !!media && !!project.media[media.media]?.info.hasAudio;
  const many = ui.selection.length > 1;
  const off = syncOffset(c.id);
  const mc = A.multicamAt(c.start);
  return [
    cmd(t('Split at playhead'), 'clip.split'),
    cmd(t('Delete left of playhead'), 'clip.deleteLeft'),
    cmd(t('Delete right of playhead'), 'clip.deleteRight'),
    SEP,
    cmd(t('Copy'), 'edit.copy'),
    cmd(t('Cut'), 'edit.cut'),
    cmd(t('Paste'), 'edit.paste', ui.clipboard?.kind !== 'clips' && ui.clipboard?.kind !== 'keys'),
    cmd(t('Duplicate'), 'edit.duplicate'),
    {
      label: t('Duplicate several times…'),
      action: () =>
        void askNumber(t('Duplicate'), 3, t('Number of copies'), 1, 100).then((n) =>
          n ? A.duplicate(Math.round(n)) : undefined,
        ),
    },
    cmd(t('Copy attributes'), 'edit.copyAttributes'),
    cmd(t('Paste attributes'), 'edit.pasteAttributes', ui.clipboard?.kind !== 'attributes'),
    cmd(t('Paste attributes…'), 'edit.pasteAttributesDialog', ui.clipboard?.kind !== 'attributes'),
    cmd(t('Remove attributes…'), 'edit.removeAttributes'),
    cmd(t('Delete'), 'clip.delete'),
    cmd(t('Delete and close gap'), 'clip.rippleDelete'),
    SEP,
    ...(off
      ? [
          {
            label: t('Out of sync'),
            submenu: [
              { label: t('Move into sync'), action: () => void A.resyncClip('move') },
              { label: t('Slip into sync'), action: () => void A.resyncClip('slip') },
            ],
          },
          SEP,
        ]
      : []),
    ...(hasAudio && media
      ? [
          {
            label: t('Audio'),
            submenu: [
              {
                label: media.audio.muted ? t('Unmute clip audio') : t('Mute clip audio'),
                action: () => void setPropAll(c, 'kind.audio.muted', !media.audio.muted),
              },
              { label: t('Reset volume (0 dB)'), action: () => void setAnimAll(c, 'kind.audio.volumeDb', 0) },
              SEP,
              cmd(t('Separate audio'), 'clip.separateAudio'),
              { label: t('Extract audio to media bin'), action: () => void A.extractAudio() },
            ],
          },
        ]
      : []),
    {
      label: t('Edit'),
      submenu: [
        cmd(t('Split'), 'clip.split'),
        cmd(t('Split at scene changes'), 'clip.splitScenes', !media),
        cmd(t('Remove silences'), 'clip.removeSilences', !hasAudio),
        {
          label: t('Cut to beats'),
          disabled: !A.beatTimes().length,
          submenu: [1, 2, 4].map((n) => ({
            label: n === 1 ? t('Every beat') : t('Every {n} beats', { n }),
            action: () => void A.cutToBeats(n),
          })),
        },
        SEP,
        cmd(t('Freeze frame'), 'clip.freeze'),
        {
          label: t('Freeze frame for…'),
          disabled: !media,
          action: () =>
            void askNumber(t('Freeze frame'), 3, t('Length in seconds'), 0.1, 600).then((n) =>
              n ? A.freeze(n) : undefined,
            ),
        },
        cmd(t('Reverse'), 'clip.reverse', !media),
        cmd(t('Fit to in/out range'), 'clip.fitRange', !media),
        SEP,
        cmd(t('Mirror'), 'clip.mirror'),
        cmd(t('Rotate'), 'clip.rotate'),
        cmd(t('Crop'), 'clip.crop'),
      ],
    },
    ...(media
      ? [
          { label: t('Replace clip…'), action: () => void replaceClip() },
          { label: t('Reveal in media bin'), action: A.revealInBin },
        ]
      : []),
    {
      label: ui.expanded.includes(c.id) ? t('Hide keyframe lanes') : t('Show keyframe lanes'),
      disabled: !animatedProps(c).length,
      action: () => toggleLanes(c),
    },
    SEP,
    cmd(t('Create compound clip'), 'clip.compound'),
    ...(ui.selection.some((id) => project.clips[id]?.kind.type === 'compound')
      ? [
          cmd(t('Open compound clip'), 'clip.openCompound'),
          cmd(t('Move into compound clip'), 'clip.intoCompound', !canJoin()),
          cmd(t('Undo compound clip'), 'clip.explode'),
        ]
      : []),
    {
      label: t('Create multicam clip'),
      disabled: !many,
      submenu: [
        { label: t('Sync by audio'), action: () => void A.createMulticam('audio') },
        { label: t('Sync by timeline position'), action: () => void A.createMulticam('timeline') },
        { label: t('Sync by first frame'), action: () => void A.createMulticam('start') },
      ],
    },
    ...(mc?.clip.id === c.id
      ? [
          {
            label: t('Switch angle'),
            submenu: mc.group.angles.map((ang, i) => ({
              label: `${i + 1}  ${ang.name}`,
              checked: i === mc.angle,
              action: () => void A.run({ type: 'switchAngle', clip: c.id, angle: i, at: null }),
            })),
          },
        ]
      : []),
    cmd(t('Group'), 'clip.group', !many),
    cmd(t('Ungroup'), 'clip.ungroup', !project.groups.some((g) => g.clips.some((id) => ui.selection.includes(id)))),
    SEP,
    { label: t('Rename…'), action: () => void renameClip() },
    { label: t('Label'), submenu: labelMenu(c.label) },
    {
      label: t('Clip markers'),
      submenu: [
        cmd(t('Add at playhead'), 'marker.addClip'),
        {
          label: t('Delete nearest to playhead'),
          disabled: !c.markers?.length,
          action: () => void A.removeClipMarkers(playhead()),
        },
        { label: t('Delete all'), disabled: !c.markers?.length, action: () => void A.removeClipMarkers() },
      ],
    },
    { label: t('Select same source'), action: A.selectSame },
    cmd(c.enabled ? t('Deactivate clip') : t('Activate clip'), 'clip.toggleEnabled'),
    { label: t('Save as preset…'), action: () => void saveClipPreset(c) },
    { label: t('Save as template…'), disabled: !templateClips().length, action: () => void saveTemplate() },
    { label: t('Export selected clips'), action: () => setUi({ exportSelectedOnly: true, dialog: 'export' }) },
    rangeMenu(),
  ];
}

const rangeMenu = (): MenuItem => ({
  label: t('Range'),
  submenu: [
    cmd(t('Set in point'), 'play.setIn'),
    cmd(t('Set out point'), 'play.setOut'),
    cmd(t('Clear range'), 'play.clearRange', !A.range()),
    SEP,
    cmd(t('Lift range'), 'range.lift', !A.range()),
    cmd(t('Extract range'), 'range.extract', !A.range()),
  ],
});

/** On empty room: `track` is the one under the pointer. */
export function emptyMenu(track: string | undefined, t: number): MenuItem[] {
  const clips = track ? clipsOf(track) : [];
  const gap = clips.some((c) => c.start > t) && !clips.some((c) => c.start <= t && t < c.start + c.duration);
  return [
    { label: tr('Close gap'), disabled: !track || !gap, action: () => track && void A.closeGaps(track, t) },
    { label: tr('Close all gaps on track'), disabled: !clips.length, action: () => track && void A.closeGaps(track) },
    {
      label: tr('Insert time…'),
      action: () =>
        void askNumber(tr('Insert time'), 1, tr('Length in seconds'), 0.04, 3600).then((n) =>
          n ? A.insertTime(onFrame(t), n) : undefined,
        ),
    },
    SEP,
    {
      label: tr('Paste here'),
      disabled: ui.clipboard?.kind !== 'clips',
      action: () => {
        A.seek(t);
        void A.paste();
      },
    },
    { label: tr('Add marker here'), action: () => void A.addMarker(onFrame(t)) },
    SEP,
    { label: tr('Select all on track'), disabled: !clips.length, action: () => track && A.selectTrack(track) },
    cmd(tr('Select all'), 'edit.selectAll'),
    rangeMenu(),
    { label: tr('Markers…'), action: listMarkers },
  ];
}

export const markerMenu = (id: string): MenuItem[] => [
  { label: t('Edit marker…'), action: () => editMarker(id) },
  {
    label: t('Go to marker'),
    action: () => {
      const m = project.markers.find((x) => x.id === id);
      if (m) A.seek(m.time);
    },
  },
  { label: t('All markers…'), action: listMarkers },
  SEP,
  { label: t('Delete marker'), action: () => void A.run({ type: 'removeMarker', id }) },
  {
    label: t('Delete all markers'),
    action: () =>
      void A.run({
        type: 'batch',
        label: t('Delete markers'),
        commands: project.markers.map((m): Command => ({ type: 'removeMarker', id: m.id })),
      }),
  },
];

export function keyMenu(keys: KeyRef[]): MenuItem[] {
  const ease = (k: string) => (): void =>
    void A.run({
      type: 'batch',
      label: t('Easing'),
      commands: keys.map((r): Command => ({
        type: 'setKeyframeInterp',
        clip: r.clip,
        path: r.path,
        keyframe: r.id,
        interp: interpFromKey(k),
      })),
    });
  return [
    cmd(t('Copy keyframes'), 'edit.copy'),
    cmd(t('Paste keyframes'), 'edit.paste', ui.clipboard?.kind !== 'keys'),
    cmd(t('Delete keyframes'), 'keyframe.delete'),
    SEP,
    {
      label: t('Easing'),
      submenu: [
        { label: t('Linear'), action: ease('linear') },
        { label: t('Hold'), action: ease('hold') },
        ...EASE_PRESETS.map((e) => ({ label: e.label, action: ease(e.id) })),
      ],
    },
    { label: t('Graph editor'), action: () => setUi('keyframePanel', true) },
  ];
}

export function trackMenu(id: string, rename: () => void): MenuItem[] {
  const t = project.tracks[id];
  if (!t) return [];
  const flags = (f: { height?: number; color?: string; solo?: boolean }): void =>
    void A.run({ type: 'setTrackFlags', id, flags: f });
  const base = trackHeight(t.kind, t.isMain);
  const sizes: [string, number][] = [
    [tr('Small'), Math.round(base * 0.6)],
    [tr('Medium'), 0],
    [tr('Large'), Math.min(MAX_TRACK_H, base * 2)],
  ];
  const at = project.trackOrder.indexOf(id);
  return [
    { label: tr('Rename track'), action: rename },
    {
      label: tr('Height'),
      submenu: sizes.map(([label, h]) => ({
        label,
        checked: (t.height ?? 0) === h,
        action: () => flags({ height: h }),
      })),
    },
    {
      label: tr('Colour'),
      submenu: [
        { label: tr('None'), checked: !t.color, action: () => flags({ color: '' }) },
        ...LABEL_COLORS.map((c) => ({
          label: c.name,
          checked: t.color === c.value,
          action: () => flags({ color: c.value }),
        })),
      ],
    },
    SEP,
    { label: tr('Add track above'), action: () => void A.run({ type: 'addTrack', kind: t.kind, index: at }) },
    { label: tr('Add track below'), action: () => void A.run({ type: 'addTrack', kind: t.kind, index: at + 1 }) },
    SEP,
    { label: tr('Select all on track'), disabled: !t.clipIds.length, action: () => A.selectTrack(id) },
    { label: tr('Close all gaps'), disabled: !t.clipIds.length, action: () => void A.closeGaps(id) },
    { label: tr('Delete empty tracks'), action: () => void A.deleteEmptyTracks() },
    { label: tr('Delete track'), disabled: t.isMain, action: () => void A.run({ type: 'removeTrack', id }) },
  ];
}
