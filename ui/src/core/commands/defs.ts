// All registered commands (one code path for menus, toolbars, shortcuts).
import * as A from '../actions';
import { project } from '../store/project';
import { playhead } from '../store/playback';
import { setUi, ui } from '../store/ui';
import { addTransformKeyframes, jumpToKeyframe } from '../props';
import { registerCommands, type CommandDef } from './registry';

const hasSel = (): boolean => ui.selection.some((id) => project.clips[id]);
const hasMediaSel = (): boolean => ui.mediaSelection.some((id) => project.media[id]);
const open = (): boolean => project.open;

export function registerAllCommands(hooks: {
  newProject: () => void;
  goHome: () => void;
  quit: () => void;
  save: () => void;
}): void {
  const defs: CommandDef[] = [
    { id: 'file.new', title: 'New project', category: 'General', run: hooks.newProject },
    {
      id: 'file.import',
      title: 'Import media',
      category: 'General',
      enabled: open,
      run: async () => {
        await A.pickAndImportMedia();
      },
    },
    { id: 'file.save', title: 'Save', category: 'General', enabled: open, run: hooks.save },
    { id: 'file.export', title: 'Export', category: 'General', enabled: open, run: () => setUi('dialog', 'export') },
    { id: 'edit.undo', title: 'Undo', category: 'General', enabled: open, run: A.undo },
    { id: 'edit.redo', title: 'Redo', category: 'General', enabled: open, run: A.redo },
    { id: 'edit.cut', title: 'Cut', category: 'General', when: 'timeline', enabled: hasSel, run: A.cut },
    { id: 'edit.copy', title: 'Copy', category: 'General', when: 'timeline', enabled: hasSel, run: A.copy },
    {
      id: 'edit.paste',
      title: 'Paste',
      category: 'General',
      when: 'timeline',
      enabled: () => ui.clipboard?.kind === 'clips',
      run: A.paste,
    },
    {
      id: 'edit.duplicate',
      title: 'Duplicate',
      category: 'General',
      when: 'timeline',
      enabled: hasSel,
      run: A.duplicate,
    },
    { id: 'edit.selectAll', title: 'Select all', category: 'General', when: 'timeline', run: A.selectAll },
    {
      id: 'edit.deselect',
      title: 'Deselect',
      category: 'General',
      run: () =>
        ui.fullscreen
          ? setUi('fullscreen', false)
          : ui.dialog
            ? setUi('dialog', null)
            : setUi({ selection: [], selectedTransition: null, selectedKeyframe: null }),
    },
    {
      id: 'edit.copyAttributes',
      title: 'Copy attributes',
      category: 'General',
      enabled: hasSel,
      run: A.copyAttributes,
    },
    {
      id: 'edit.pasteAttributes',
      title: 'Paste attributes',
      category: 'General',
      enabled: () => hasSel() && ui.clipboard?.kind === 'attributes',
      run: () => A.pasteAttributes(),
    },
    { id: 'app.settings', title: 'Settings', category: 'General', run: () => setUi('dialog', 'settings') },
    { id: 'app.shortcuts', title: 'Shortcuts', category: 'General', run: () => setUi('dialog', 'shortcuts') },
    { id: 'app.home', title: 'Back to home', category: 'General', run: hooks.goHome },
    { id: 'app.quit', title: 'Quit', category: 'General', run: hooks.quit },

    { id: 'play.toggle', title: 'Play / Pause', category: 'Playback', enabled: open, run: A.togglePlay },
    { id: 'play.range', title: 'Play range', category: 'Playback', enabled: open, run: A.playRange },
    { id: 'play.reverse', title: 'Shuttle reverse', category: 'Playback', enabled: open, run: () => A.shuttle(-1) },
    { id: 'play.stop', title: 'Shuttle stop', category: 'Playback', enabled: open, run: () => A.shuttle(0) },
    { id: 'play.forward', title: 'Shuttle forward', category: 'Playback', enabled: open, run: () => A.shuttle(1) },
    {
      id: 'play.prevFrame',
      title: 'Previous frame',
      category: 'Playback',
      when: 'timeline',
      run: () => A.stepFrames(-1),
    },
    { id: 'play.nextFrame', title: 'Next frame', category: 'Playback', when: 'timeline', run: () => A.stepFrames(1) },
    { id: 'play.back5', title: 'Back 5 frames', category: 'Playback', when: 'timeline', run: () => A.stepFrames(-5) },
    {
      id: 'play.forward5',
      title: 'Forward 5 frames',
      category: 'Playback',
      when: 'timeline',
      run: () => A.stepFrames(5),
    },
    {
      id: 'play.prevEdit',
      title: 'Previous edit point',
      category: 'Playback',
      when: 'timeline',
      run: () => A.jumpEdit(-1),
    },
    { id: 'play.nextEdit', title: 'Next edit point', category: 'Playback', when: 'timeline', run: () => A.jumpEdit(1) },
    { id: 'play.start', title: 'Go to start', category: 'Playback', run: () => A.seek(0) },
    { id: 'play.end', title: 'Go to end', category: 'Playback', run: () => A.seek(Number.MAX_SAFE_INTEGER) },
    { id: 'play.setIn', title: 'Set in point', category: 'Playback', run: A.setIn },
    { id: 'play.setOut', title: 'Set out point', category: 'Playback', run: A.setOut },
    { id: 'play.clearRange', title: 'Clear range', category: 'Playback', run: A.clearRange },
    {
      id: 'player.fullscreen',
      title: 'Fullscreen preview',
      category: 'Playback',
      run: () => setUi('fullscreen', !ui.fullscreen),
    },
    {
      id: 'player.fit',
      title: 'Fit preview to window',
      category: 'Playback',
      run: () => window.dispatchEvent(new Event('flickline:player-fit')),
    },

    {
      id: 'clip.split',
      title: 'Split',
      category: 'Editing',
      when: 'timeline',
      enabled: open,
      run: () => A.split(false),
    },
    {
      id: 'clip.splitAll',
      title: 'Split all tracks',
      category: 'Editing',
      when: 'timeline',
      enabled: open,
      run: () => A.split(true),
    },
    {
      id: 'clip.deleteLeft',
      title: 'Delete left',
      category: 'Editing',
      when: 'timeline',
      enabled: open,
      run: () => A.deleteSide('left'),
    },
    {
      id: 'clip.deleteRight',
      title: 'Delete right',
      category: 'Editing',
      when: 'timeline',
      enabled: open,
      run: () => A.deleteSide('right'),
    },
    { id: 'clip.delete', title: 'Delete', category: 'Editing', when: 'timeline', run: () => A.deleteSelected(false) },
    {
      id: 'media.delete',
      title: 'Remove selected media',
      category: 'Media',
      when: 'media',
      enabled: hasMediaSel,
      run: () => A.removeMedia(ui.mediaSelection),
    },
    {
      id: 'media.selectAll',
      title: 'Select all media',
      category: 'Media',
      when: 'media',
      run: () => setUi('mediaSelection', [...project.mediaOrder]),
    },
    {
      id: 'media.add',
      title: 'Add selected media to timeline',
      category: 'Media',
      when: 'media',
      enabled: hasMediaSel,
      run: () => A.addMediaSelection(),
    },
    {
      id: 'media.preview',
      title: 'Preview selected media',
      category: 'Media',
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
      title: 'Ripple delete',
      category: 'Editing',
      when: 'timeline',
      enabled: hasSel,
      run: () => A.deleteSelected(true),
    },
    {
      id: 'tool.select',
      title: 'Select tool',
      category: 'Editing',
      when: 'timeline',
      run: () => setUi('tool', 'select'),
    },
    { id: 'tool.split', title: 'Split tool', category: 'Editing', when: 'timeline', run: () => setUi('tool', 'split') },
    {
      id: 'clip.toggleEnabled',
      title: 'Deactivate clip',
      category: 'Editing',
      when: 'timeline',
      enabled: hasSel,
      run: A.toggleEnabled,
    },
    { id: 'clip.group', title: 'Group', category: 'Editing', enabled: () => ui.selection.length > 1, run: A.group },
    { id: 'clip.ungroup', title: 'Ungroup', category: 'Editing', enabled: hasSel, run: A.ungroup },
    { id: 'clip.compound', title: 'Create compound clip', category: 'Editing', enabled: hasSel, run: A.compound },
    {
      id: 'clip.splitScenes',
      title: 'Split at scene changes',
      category: 'Editing',
      enabled: hasSel,
      run: () => A.splitAtScenes(),
    },
    {
      id: 'clip.removeSilences',
      title: 'Remove silences',
      category: 'Editing',
      enabled: hasSel,
      run: () => A.removeSilences(),
    },
    {
      id: 'multicam.create',
      title: 'Create multicam clip (sync by audio)',
      category: 'Multicam',
      enabled: () => ui.selection.length > 1 || ui.mediaSelection.length > 1,
      run: () => A.createMulticam('audio'),
    },
    {
      id: 'multicam.view',
      title: 'Angle viewer',
      category: 'Multicam',
      enabled: () => project.multicam.length > 0,
      run: () => A.toggleMulticamView(),
    },
    ...Array.from({ length: 9 }, (_, i) => ({
      id: `multicam.angle${i + 1}`,
      title: `Switch to angle ${i + 1}`,
      category: 'Multicam',
      enabled: () => i < (A.multicamAt(playhead())?.group.angles.length ?? 0),
      run: () => A.switchAngle(i),
    })),
    { id: 'clip.explode', title: 'Undo compound clip', category: 'Editing', enabled: hasSel, run: A.explode },
    { id: 'clip.separateAudio', title: 'Separate audio', category: 'Editing', enabled: hasSel, run: A.separateAudio },
    { id: 'clip.freeze', title: 'Freeze frame', category: 'Editing', enabled: open, run: A.freeze },
    { id: 'clip.reverse', title: 'Reverse', category: 'Editing', enabled: hasSel, run: A.reverse },
    { id: 'clip.mirror', title: 'Mirror', category: 'Editing', enabled: hasSel, run: A.mirror },
    { id: 'clip.rotate', title: 'Rotate', category: 'Editing', enabled: hasSel, run: A.rotate90 },
    { id: 'clip.crop', title: 'Crop', category: 'Editing', enabled: hasSel, run: () => setUi('dialog', 'crop') },
    {
      id: 'clip.speedPanel',
      title: 'Speed panel',
      category: 'Editing',
      enabled: hasSel,
      run: () => setUi('inspectorTab', 'speed'),
    },
    {
      id: 'clip.curveSpeed',
      title: 'Curve speed',
      category: 'Editing',
      enabled: hasSel,
      run: () => setUi({ inspectorTab: 'speed', inspectorSub: { ...ui.inspectorSub, speed: 'curve' } }),
    },
    { id: 'clip.volumeUp', title: 'Volume +1 dB', category: 'Editing', enabled: hasSel, run: () => A.volumeStep(1) },
    { id: 'clip.volumeDown', title: 'Volume −1 dB', category: 'Editing', enabled: hasSel, run: () => A.volumeStep(-1) },
    {
      id: 'clip.nudgeLeft',
      title: 'Nudge left 1 frame',
      category: 'Editing',
      when: 'timeline',
      run: () => A.nudge(-1),
    },
    {
      id: 'clip.nudgeRight',
      title: 'Nudge right 1 frame',
      category: 'Editing',
      when: 'timeline',
      run: () => A.nudge(1),
    },
    {
      id: 'clip.trackUp',
      title: 'Move clip to track above',
      category: 'Editing',
      when: 'timeline',
      run: () => A.moveTrack(-1),
    },
    {
      id: 'clip.trackDown',
      title: 'Move clip to track below',
      category: 'Editing',
      when: 'timeline',
      run: () => A.moveTrack(1),
    },
    {
      id: 'select.left',
      title: 'Select clips left of playhead',
      category: 'Editing',
      when: 'timeline',
      run: () => A.selectSide('left'),
    },
    {
      id: 'select.right',
      title: 'Select clips right of playhead',
      category: 'Editing',
      when: 'timeline',
      run: () => A.selectSide('right'),
    },
    {
      id: 'select.underPlayhead',
      title: 'Select clip under playhead',
      category: 'Editing',
      when: 'timeline',
      run: A.selectUnderPlayhead,
    },
    { id: 'text.add', title: 'Add text', category: 'Editing', enabled: open, run: () => A.addText() },

    {
      id: 'timeline.magnet',
      title: 'Main track magnet',
      category: 'Timeline',
      when: 'timeline',
      enabled: open,
      run: () => A.toggleFlag('magnet'),
    },
    {
      id: 'timeline.snap',
      title: 'Auto snapping',
      category: 'Timeline',
      when: 'timeline',
      run: () => setUi('snapping', !ui.snapping),
    },
    {
      id: 'timeline.linkage',
      title: 'Linkage',
      category: 'Timeline',
      when: 'timeline',
      enabled: open,
      run: () => A.toggleFlag('linkage'),
    },
    {
      id: 'timeline.axis',
      title: 'Preview axis',
      category: 'Timeline',
      when: 'timeline',
      run: () => setUi('previewAxis', !ui.previewAxis),
    },
    { id: 'timeline.zoomIn', title: 'Zoom in', category: 'Zoom/Nav', run: () => A.zoom(1.25) },
    { id: 'timeline.zoomOut', title: 'Zoom out', category: 'Zoom/Nav', run: () => A.zoom(0.8) },
    { id: 'timeline.fit', title: 'Fit timeline', category: 'Zoom/Nav', run: A.zoomFit },

    { id: 'marker.add', title: 'Add marker', category: 'Markers', when: 'timeline', enabled: open, run: A.addMarker },
    {
      id: 'marker.addEdit',
      title: 'Add marker and edit',
      category: 'Markers',
      when: 'timeline',
      enabled: open,
      run: A.addMarker,
    },
    { id: 'marker.next', title: 'Next marker', category: 'Markers', when: 'timeline', run: () => A.jumpMarker(1) },
    { id: 'marker.prev', title: 'Previous marker', category: 'Markers', when: 'timeline', run: () => A.jumpMarker(-1) },

    {
      id: 'keyframe.panel',
      title: 'Keyframe graph panel',
      category: 'Keyframes',
      run: () => setUi('keyframePanel', !ui.keyframePanel),
    },
    {
      id: 'keyframe.add',
      title: 'Add keyframe (transform)',
      category: 'Keyframes',
      enabled: hasSel,
      run: async () => {
        const c = A.selectedClips()[0];
        if (c) await addTransformKeyframes(c);
      },
    },
    {
      id: 'keyframe.prev',
      title: 'Previous keyframe',
      category: 'Keyframes',
      enabled: hasSel,
      run: () => {
        const c = A.selectedClips()[0];
        if (c) jumpToKeyframe(c, -1);
      },
    },
    {
      id: 'keyframe.next',
      title: 'Next keyframe',
      category: 'Keyframes',
      enabled: hasSel,
      run: () => {
        const c = A.selectedClips()[0];
        if (c) jumpToKeyframe(c, 1);
      },
    },
    {
      id: 'keyframe.delete',
      title: 'Delete selected keyframe',
      category: 'Keyframes',
      when: 'keyframe',
      run: () => A.deleteSelected(false),
    },
    {
      id: 'debug.overlay',
      title: 'Performance overlay',
      category: 'Debug',
      run: () => setUi('debugOverlay', !ui.debugOverlay),
    },
  ];
  registerCommands(defs);
}
