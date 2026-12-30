// All registered commands (one code path for menus, toolbars, shortcuts).
import { startCrop } from '../crop';
import * as A from '../actions';
import { project } from '../store/project';
import { playhead, playing } from '../store/playback';
import { setUi, toast, ui, type Dock } from '../store/ui';
import { addTransformKeyframes, jumpToKeyframe } from '../props';
import { reorder } from '../arrange';
import { acrossTracks, alongTrack } from '../clipNav';
import { addCaption } from '../captions';
import { copyGrade, pasteGrade } from '../grade';
import { defaultTransition } from '../library';
import { clearRendered, renderRange } from '../rendered';
import { isTextClip, openText } from '../textSession';
import { openPasteAttributes, openRemoveAttributes } from '../../features/AttributesDialog';
import { editMarker, listMarkers } from '../../features/timeline/MarkerDialog';
import { copyFrame } from '../../features/export/StillDialog';
import { renameClip } from '../../features/timeline/menus';
import { canPlace, makeSubclip, markSource, placeSource, setMarks, sourceAsset } from '../source';
import { canJoin, joinCompound, mainTimeline, openCompound, openScope } from '../scope';
import { api } from '../ipc';
import { saveWorkspace } from '../workspaces';
import { t } from '../i18n';
import { registerCommands, type CommandDef } from './registry';

const hasSel = (): boolean => ui.selection.some((id) => project.clips[id]);
const hasMediaSel = (): boolean => ui.mediaSelection.some((id) => project.media[id]);
const open = (): boolean => project.open;

const dock = (id: Dock, title: string): CommandDef => ({
  id: `view.${id}`,
  title,
  category: t('View'),
  enabled: open,
  run: () => setUi('dock', ui.dock === id ? null : id),
});

export function registerAllCommands(hooks: {
  newProject: () => void;
  goHome: () => void;
  quit: () => void;
  save: () => void;
}): void {
  const defs: CommandDef[] = [
    { id: 'file.new', title: t('New project'), category: t('General'), run: hooks.newProject },
    {
      id: 'file.import',
      title: t('Import media'),
      category: t('General'),
      enabled: open,
      run: async () => {
        await A.pickAndImportMedia();
      },
    },
    { id: 'app.palette', title: t('Command palette'), category: t('General'), run: () => setUi('dialog', 'palette') },
    {
      id: 'view.playerWindow',
      title: t('Player in a window of its own'),
      category: t('View'),
      enabled: open,
      run: () =>
        api()
          .playerWindow.open()
          .catch((e: unknown) => toast(e instanceof Error ? e.message : String(e), 'error')),
    },
    {
      id: 'app.diagnostics',
      title: t('Diagnostics…'),
      category: t('General'),
      run: () => setUi('dialog', 'diagnostics'),
    },
    {
      id: 'clip.selectNext',
      title: t('Next clip on the track'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => alongTrack(1),
    },
    {
      id: 'clip.selectPrev',
      title: t('Previous clip on the track'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => alongTrack(-1),
    },
    {
      id: 'clip.selectAbove',
      title: t('Clip on the track above'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => acrossTracks(-1),
    },
    {
      id: 'clip.selectBelow',
      title: t('Clip on the track below'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => acrossTracks(1),
    },
    { id: 'view.saveWorkspace', title: t('Save workspace…'), category: t('View'), enabled: open, run: saveWorkspace },
    { id: 'file.save', title: t('Save'), category: t('General'), enabled: open, run: hooks.save },
    {
      id: 'file.export',
      title: t('Export'),
      category: t('General'),
      enabled: open,
      run: () => {
        if (playing()) A.pause();
        return mainTimeline().then(() => setUi('dialog', 'export'));
      },
    },
    { id: 'file.exports', title: t('Export queue'), category: t('General'), run: () => setUi('dialog', 'exports') },
    {
      id: 'file.still',
      title: t('Save frame as a picture'),
      category: t('General'),
      enabled: open,
      run: () => setUi('dialog', 'still'),
    },
    {
      id: 'file.copyFrame',
      title: t('Copy frame'),
      category: t('General'),
      enabled: open,
      run: () => copyFrame(playhead()),
    },
    { id: 'edit.undo', title: t('Undo'), category: t('General'), enabled: open, run: A.undo },
    { id: 'edit.redo', title: t('Redo'), category: t('General'), enabled: open, run: A.redo },
    { id: 'edit.cut', title: t('Cut'), category: t('General'), when: 'timeline', enabled: hasSel, run: A.cut },
    {
      id: 'edit.copy',
      title: t('Copy'),
      category: t('General'),
      when: 'timeline',
      enabled: () => hasSel() || ui.selectedKeys.length > 0,
      run: A.copy,
    },
    {
      id: 'edit.paste',
      title: t('Paste'),
      category: t('General'),
      when: 'timeline',
      enabled: () => ui.clipboard?.kind === 'clips' || ui.clipboard?.kind === 'keys',
      run: A.paste,
    },
    {
      id: 'edit.duplicate',
      title: t('Duplicate'),
      category: t('General'),
      when: 'timeline',
      enabled: hasSel,
      run: () => A.duplicate(),
    },
    { id: 'edit.selectAll', title: t('Select all'), category: t('General'), when: 'timeline', run: A.selectAll },
    {
      id: 'edit.deselect',
      title: t('Deselect'),
      category: t('General'),
      run: () =>
        ui.fullscreen
          ? setUi('fullscreen', false)
          : ui.dialog
            ? setUi('dialog', null)
            : setUi({ selection: [], selectedTransition: null, selectedKeys: [] }),
    },
    {
      id: 'edit.copyAttributes',
      title: t('Copy attributes'),
      category: t('General'),
      enabled: hasSel,
      run: A.copyAttributes,
    },
    {
      id: 'edit.pasteAttributes',
      title: t('Paste attributes'),
      category: t('General'),
      enabled: () => hasSel() && ui.clipboard?.kind === 'attributes',
      run: () => A.pasteAttributes(),
    },
    {
      id: 'edit.pasteAttributesDialog',
      title: t('Paste attributes…'),
      category: t('General'),
      enabled: () => hasSel() && ui.clipboard?.kind === 'attributes',
      run: openPasteAttributes,
    },
    {
      id: 'edit.removeAttributes',
      title: t('Remove attributes…'),
      category: t('General'),
      enabled: hasSel,
      run: openRemoveAttributes,
    },
    { id: 'app.settings', title: t('Settings'), category: t('General'), run: () => setUi('dialog', 'settings') },
    { id: 'app.shortcuts', title: t('Shortcuts'), category: t('General'), run: () => setUi('dialog', 'shortcuts') },
    { id: 'app.home', title: t('Back to home'), category: t('General'), run: hooks.goHome },
    { id: 'app.quit', title: t('Quit'), category: t('General'), run: hooks.quit },

    { id: 'play.toggle', title: t('Play / Pause'), category: t('Playback'), enabled: open, run: A.togglePlay },
    { id: 'play.range', title: t('Play range'), category: t('Playback'), enabled: open, run: A.playRange },
    {
      id: 'play.reverse',
      title: t('Shuttle reverse'),
      category: t('Playback'),
      enabled: open,
      run: () => A.shuttle(-1),
    },
    { id: 'play.stop', title: t('Shuttle stop'), category: t('Playback'), enabled: open, run: () => A.shuttle(0) },
    {
      id: 'play.forward',
      title: t('Shuttle forward'),
      category: t('Playback'),
      enabled: open,
      run: () => A.shuttle(1),
    },
    {
      id: 'play.prevFrame',
      title: t('Previous frame'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.stepFrames(-1),
    },
    {
      id: 'play.nextFrame',
      title: t('Next frame'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.stepFrames(1),
    },
    {
      id: 'play.back5',
      title: t('Back 5 frames'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.stepFrames(-5),
    },
    {
      id: 'play.forward5',
      title: t('Forward 5 frames'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.stepFrames(5),
    },
    {
      id: 'play.prevEdit',
      title: t('Previous edit point'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.jumpEdit(-1),
    },
    {
      id: 'play.nextEdit',
      title: t('Next edit point'),
      category: t('Playback'),
      when: 'timeline',
      run: () => A.jumpEdit(1),
    },
    { id: 'play.start', title: t('Go to start'), category: t('Playback'), run: () => A.seekMonitor(0) },
    {
      id: 'play.end',
      title: t('Go to end'),
      category: t('Playback'),
      run: () => A.seekMonitor(Number.MAX_SAFE_INTEGER),
    },
    {
      id: 'play.setIn',
      title: t('Set in point'),
      category: t('Playback'),
      run: () => (ui.sourcePreviewId ? markSource('start') : A.setIn()),
    },
    {
      id: 'play.setOut',
      title: t('Set out point'),
      category: t('Playback'),
      run: () => (ui.sourcePreviewId ? markSource('end') : A.setOut()),
    },
    {
      id: 'play.clearRange',
      title: t('Clear range'),
      category: t('Playback'),
      run: () => {
        const a = sourceAsset();
        if (a) void setMarks(a, null);
        else A.clearRange();
      },
    },
    {
      id: 'source.insert',
      title: t('Insert source at the playhead'),
      category: t('Media'),
      enabled: canPlace,
      run: () => placeSource('insert'),
    },
    {
      id: 'source.overwrite',
      title: t('Overwrite with source'),
      category: t('Media'),
      enabled: canPlace,
      run: () => placeSource('overwrite'),
    },
    {
      id: 'source.append',
      title: t('Append source to the timeline'),
      category: t('Media'),
      enabled: canPlace,
      run: () => placeSource('append'),
    },
    {
      id: 'source.subclip',
      title: t('New subclip from marks'),
      category: t('Media'),
      enabled: () => !!sourceAsset(),
      run: () => makeSubclip(),
    },
    {
      id: 'player.fullscreen',
      title: t('Fullscreen preview'),
      category: t('Playback'),
      run: () => setUi('fullscreen', !ui.fullscreen),
    },
    {
      id: 'player.fit',
      title: t('Fit preview to window'),
      category: t('Playback'),
      run: () => window.dispatchEvent(new Event('flickline:player-fit')),
    },

    {
      id: 'clip.split',
      title: t('Split'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.split(false),
    },
    {
      id: 'clip.splitAll',
      title: t('Split all tracks'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.split(true),
    },
    {
      id: 'clip.deleteLeft',
      title: t('Delete left'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.deleteSide('left'),
    },
    {
      id: 'clip.deleteRight',
      title: t('Delete right'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.deleteSide('right'),
    },
    {
      id: 'clip.delete',
      title: t('Delete'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.deleteSelected(false),
    },
    {
      id: 'media.delete',
      title: t('Remove selected media'),
      category: t('Media'),
      when: 'media',
      enabled: hasMediaSel,
      run: () => A.removeMedia(ui.mediaSelection),
    },
    {
      id: 'media.selectAll',
      title: t('Select all media'),
      category: t('Media'),
      when: 'media',
      run: () => setUi('mediaSelection', [...project.mediaOrder]),
    },
    {
      id: 'media.add',
      title: t('Add selected media to timeline'),
      category: t('Media'),
      when: 'media',
      enabled: hasMediaSel,
      run: () => A.addMediaSelection(),
    },
    {
      id: 'media.preview',
      title: t('Preview selected media'),
      category: t('Media'),
      when: 'media',
      enabled: hasMediaSel,
      run: () =>
        setUi(
          'sourcePreviewId',
          ui.sourcePreviewId ? null : (ui.mediaSelection.find((id) => project.media[id]) ?? null),
        ),
    },
    {
      id: 'clip.rippleDelete',
      title: t('Ripple delete'),
      category: t('Editing'),
      when: 'timeline',
      enabled: hasSel,
      run: () => A.deleteSelected(true),
    },
    {
      id: 'tool.select',
      title: t('Select tool'),
      category: t('Editing'),
      when: 'timeline',
      run: () => setUi('tool', 'select'),
    },
    ...(
      [
        ['split', t('Split tool')],
        ['ripple', t('Ripple trim tool')],
        ['roll', t('Roll cut tool')],
        ['slip', t('Slip tool')],
        ['slide', t('Slide tool')],
        ['hand', t('Hand tool')],
      ] as const
    ).map(([id, title]): CommandDef => ({
      id: `tool.${id}`,
      title,
      category: t('Editing'),
      when: 'timeline',
      run: () => setUi('tool', id),
    })),
    {
      id: 'clip.rename',
      title: t('Rename clip / edit text'),
      category: t('Editing'),
      when: 'timeline',
      enabled: hasSel,
      run: () => {
        const c = project.clips[ui.selection[0] ?? ''];
        return c && isTextClip(c) ? openText(c.id, { canvas: true, at: 'all' }) : renameClip();
      },
    },
    {
      id: 'clip.fitRange',
      title: t('Fit clip to range'),
      category: t('Editing'),
      when: 'timeline',
      enabled: hasSel,
      run: A.fitToRange,
    },
    {
      id: 'range.lift',
      title: t('Lift range (leave a gap)'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.deleteRange(false),
    },
    {
      id: 'range.extract',
      title: t('Extract range (close the gap)'),
      category: t('Editing'),
      when: 'timeline',
      enabled: open,
      run: () => A.deleteRange(true),
    },
    {
      id: 'clip.toggleEnabled',
      title: t('Deactivate clip'),
      category: t('Editing'),
      when: 'timeline',
      enabled: hasSel,
      run: A.toggleEnabled,
    },
    {
      id: 'clip.group',
      title: t('Group'),
      category: t('Editing'),
      enabled: () => ui.selection.length > 1,
      run: A.group,
    },
    { id: 'clip.ungroup', title: t('Ungroup'), category: t('Editing'), enabled: hasSel, run: A.ungroup },
    { id: 'clip.compound', title: t('Create compound clip'), category: t('Editing'), enabled: hasSel, run: A.compound },
    {
      id: 'clip.splitScenes',
      title: t('Split at scene changes'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => A.splitAtScenes(),
    },
    {
      id: 'clip.removeSilences',
      title: t('Remove silences'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => A.removeSilences(),
    },
    {
      id: 'multicam.create',
      title: t('Create multicam clip (sync by audio)'),
      category: t('Multicam'),
      enabled: () => ui.selection.length > 1 || ui.mediaSelection.length > 1,
      run: () => A.createMulticam('audio'),
    },
    {
      id: 'multicam.view',
      title: t('Angle viewer'),
      category: t('Multicam'),
      enabled: () => project.multicam.length > 0,
      run: () => A.toggleMulticamView(),
    },
    ...Array.from({ length: 9 }, (_, i) => ({
      id: `multicam.angle${i + 1}`,
      title: t('Switch to angle {i}', { i: i + 1 }),
      category: t('Multicam'),
      enabled: () => i < (A.multicamAt(playhead())?.group.angles.length ?? 0),
      run: () => A.switchAngle(i),
    })),
    {
      id: 'clip.openCompound',
      title: t('Open compound clip'),
      category: t('Editing'),
      enabled: () => A.selectedClips().some((c) => c.kind.type === 'compound'),
      run: () => {
        const c = A.selectedClips().find((x) => x.kind.type === 'compound');
        if (c) return openCompound(c.id);
      },
    },
    {
      id: 'timeline.up',
      title: t('Leave compound clip'),
      category: t('Editing'),
      enabled: () => project.scope.length > 0,
      run: () => openScope(project.scope.slice(0, -1).map((s) => s.id)),
    },
    {
      id: 'clip.intoCompound',
      title: t('Move into the selected compound clip'),
      category: t('Editing'),
      enabled: canJoin,
      run: joinCompound,
    },
    { id: 'clip.explode', title: t('Undo compound clip'), category: t('Editing'), enabled: hasSel, run: A.explode },
    {
      id: 'clip.separateAudio',
      title: t('Separate audio'),
      category: t('Editing'),
      enabled: hasSel,
      run: A.separateAudio,
    },
    {
      id: 'clip.defaultTransition',
      title: t('Add default transition'),
      category: t('Editing'),
      enabled: open,
      run: () => A.addTransition(defaultTransition()),
    },
    {
      id: 'render.range',
      title: t('Render selection for smooth playback'),
      category: t('General'),
      enabled: open,
      run: renderRange,
    },
    {
      id: 'render.clear',
      title: t('Delete rendered parts'),
      category: t('General'),
      enabled: open,
      run: clearRendered,
    },
    {
      id: 'view.compare',
      title: t('Compare before and after color'),
      category: t('View'),
      enabled: open,
      run: () => setUi('compare', ui.compare === null ? 0.5 : null),
    },
    { id: 'grade.copy', title: t('Copy color'), category: t('Editing'), enabled: hasSel, run: copyGrade },
    { id: 'grade.paste', title: t('Paste color'), category: t('Editing'), enabled: hasSel, run: pasteGrade },
    { id: 'clip.freeze', title: t('Freeze frame'), category: t('Editing'), enabled: open, run: () => A.freeze() },
    { id: 'clip.reverse', title: t('Reverse'), category: t('Editing'), enabled: hasSel, run: A.reverse },
    { id: 'clip.mirror', title: t('Mirror'), category: t('Editing'), enabled: hasSel, run: A.mirror },
    { id: 'clip.rotate', title: t('Rotate'), category: t('Editing'), enabled: hasSel, run: A.rotate90 },
    { id: 'clip.crop', title: t('Crop'), category: t('Editing'), enabled: hasSel, run: () => startCrop() },
    {
      id: 'clip.speedPanel',
      title: t('Speed panel'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => setUi('inspectorTab', 'speed'),
    },
    {
      id: 'clip.curveSpeed',
      title: t('Curve speed'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => setUi({ inspectorTab: 'speed', inspectorSub: { ...ui.inspectorSub, speed: 'curve' } }),
    },
    {
      id: 'clip.volumeUp',
      title: t('Volume +1 dB'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => A.volumeStep(1),
    },
    {
      id: 'clip.volumeDown',
      title: t('Volume −1 dB'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => A.volumeStep(-1),
    },
    {
      id: 'clip.nudgeLeft',
      title: t('Nudge left 1 frame'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.nudge(-1),
    },
    {
      id: 'clip.nudgeRight',
      title: t('Nudge right 1 frame'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.nudge(1),
    },
    {
      id: 'clip.trackUp',
      title: t('Move clip to track above'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.moveTrack(-1),
    },
    {
      id: 'clip.trackDown',
      title: t('Move clip to track below'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.moveTrack(1),
    },
    {
      id: 'select.left',
      title: t('Select clips left of playhead'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.selectSide('left'),
    },
    {
      id: 'select.right',
      title: t('Select clips right of playhead'),
      category: t('Editing'),
      when: 'timeline',
      run: () => A.selectSide('right'),
    },
    {
      id: 'select.underPlayhead',
      title: t('Select clip under playhead'),
      category: t('Editing'),
      when: 'timeline',
      run: A.selectUnderPlayhead,
    },
    { id: 'caption.add', title: t('Add caption'), category: t('General'), enabled: open, run: () => addCaption() },
    {
      id: 'text.edit',
      title: t('Edit text on canvas'),
      category: t('Editing'),
      when: 'timeline',
      enabled: () => ui.selection.length === 1 && isTextClip(project.clips[ui.selection[0] ?? '']),
      run: () => openText(ui.selection[0] ?? '', { canvas: true, at: 'all' }),
    },
    {
      id: 'clip.forward',
      title: t('Bring forward'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => reorder('forward'),
    },
    {
      id: 'clip.backward',
      title: t('Send backward'),
      category: t('Editing'),
      enabled: hasSel,
      run: () => reorder('backward'),
    },
    { id: 'text.add', title: t('Add text'), category: t('Editing'), enabled: open, run: () => A.addText() },

    {
      id: 'timeline.magnet',
      title: t('Main track magnet'),
      category: t('Timeline'),
      when: 'timeline',
      enabled: open,
      run: () => A.toggleFlag('magnet'),
    },
    {
      id: 'timeline.snap',
      title: t('Auto snapping'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => setUi('snapping', !ui.snapping),
    },
    {
      id: 'timeline.linkage',
      title: t('Linkage'),
      category: t('Timeline'),
      when: 'timeline',
      enabled: open,
      run: () => A.toggleFlag('linkage'),
    },
    {
      id: 'timeline.axis',
      title: t('Preview axis'),
      category: t('Timeline'),
      when: 'timeline',
      run: () => setUi('previewAxis', !ui.previewAxis),
    },
    { id: 'timeline.zoomIn', title: t('Zoom in'), category: t('Zoom/Nav'), run: () => A.zoom(1.25) },
    { id: 'timeline.zoomOut', title: t('Zoom out'), category: t('Zoom/Nav'), run: () => A.zoom(0.8) },
    { id: 'timeline.fit', title: t('Fit timeline'), category: t('Zoom/Nav'), run: A.zoomFit },
    { id: 'timeline.zoomSelection', title: t('Zoom to selection'), category: t('Zoom/Nav'), run: A.zoomSelection },
    { id: 'marker.list', title: t('Markers'), category: t('Markers'), enabled: open, run: listMarkers },

    {
      id: 'marker.add',
      title: t('Add marker'),
      category: t('Markers'),
      when: 'timeline',
      enabled: open,
      run: async () => {
        await A.addMarker();
      },
    },
    {
      id: 'marker.addEdit',
      title: t('Add marker and edit'),
      category: t('Markers'),
      when: 'timeline',
      enabled: open,
      run: async () => {
        const id = await A.addMarker();
        if (id) editMarker(id);
      },
    },
    {
      id: 'marker.addClip',
      title: t('Add clip marker'),
      category: t('Markers'),
      when: 'timeline',
      enabled: hasSel,
      run: () => A.addClipMarker(),
    },
    {
      id: 'marker.next',
      title: t('Next marker'),
      category: t('Markers'),
      when: 'timeline',
      run: () => A.jumpMarker(1),
    },
    {
      id: 'marker.prev',
      title: t('Previous marker'),
      category: t('Markers'),
      when: 'timeline',
      run: () => A.jumpMarker(-1),
    },

    {
      id: 'keyframe.panel',
      title: t('Keyframe graph panel'),
      category: t('Keyframes'),
      run: () => setUi('keyframePanel', !ui.keyframePanel),
    },
    dock('mixer', t('Mixer')),
    dock('scopes', t('Scopes')),
    dock('history', t('Edit history')),
    {
      id: 'keyframe.add',
      title: t('Add keyframe (transform)'),
      category: t('Keyframes'),
      enabled: hasSel,
      run: async () => {
        const c = A.selectedClips()[0];
        if (c) await addTransformKeyframes(c);
      },
    },
    {
      id: 'keyframe.prev',
      title: t('Previous keyframe'),
      category: t('Keyframes'),
      enabled: hasSel,
      run: () => {
        const c = A.selectedClips()[0];
        if (c) jumpToKeyframe(c, -1);
      },
    },
    {
      id: 'keyframe.next',
      title: t('Next keyframe'),
      category: t('Keyframes'),
      enabled: hasSel,
      run: () => {
        const c = A.selectedClips()[0];
        if (c) jumpToKeyframe(c, 1);
      },
    },
    {
      id: 'keyframe.delete',
      title: t('Delete selected keyframe'),
      category: t('Keyframes'),
      when: 'keyframe',
      run: () => A.deleteSelected(false),
    },
    {
      id: 'keyframe.nudgeLeft',
      title: t('Move keyframes 1 frame left'),
      category: t('Keyframes'),
      when: 'keyframe',
      run: () => A.nudgeKeys(-1),
    },
    {
      id: 'keyframe.nudgeRight',
      title: t('Move keyframes 1 frame right'),
      category: t('Keyframes'),
      when: 'keyframe',
      run: () => A.nudgeKeys(1),
    },
    {
      id: 'debug.overlay',
      title: t('Performance overlay'),
      category: t('Debug'),
      run: () => setUi('debugOverlay', !ui.debugOverlay),
    },
  ];
  registerCommands(defs);
}
