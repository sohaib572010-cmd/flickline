// Normalized mirror of the Rust project (ADR-0005), updated by revisioned
// entity patches. Reads are cheap; hot paths (timeline canvas) read the store
// imperatively inside their render loops.
import { batch } from 'solid-js';
import { createStore, produce, reconcile } from 'solid-js/store';
import type {
  ApplyResult,
  Clip,
  ClipGroup,
  MulticamGroup,
  EntityChange,
  Marker,
  MediaAsset,
  Preset,
  Project,
  ProjectSettings,
  TrackHeader,
} from '../ipc/model';

export interface TrackState extends TrackHeader {
  clipIds: string[];
}

export interface ClipState extends Clip {
  trackId: string;
}

export interface ProjectState {
  open: boolean;
  id: string;
  name: string;
  rev: number;
  settings: ProjectSettings | null;
  media: Record<string, MediaAsset>;
  mediaOrder: string[];
  tracks: Record<string, TrackState>;
  trackOrder: string[];
  clips: Record<string, ClipState>;
  markers: Marker[];
  groups: ClipGroup[];
  multicam: MulticamGroup[];
  presets: Preset[];
  undoLabel: string | null;
  redoLabel: string | null;
  /** Bumped on every applied patch (cheap change signal for canvases). */
  version: number;
}

const empty = (): ProjectState => ({
  open: false,
  id: '',
  name: '',
  rev: 0,
  settings: null,
  media: {},
  mediaOrder: [],
  tracks: {},
  trackOrder: [],
  clips: {},
  markers: [],
  groups: [],
  multicam: [],
  presets: [],
  undoLabel: null,
  redoLabel: null,
  version: 0,
});

export const [project, setProject] = createStore<ProjectState>(empty());

/** Replaces the mirror with a full snapshot. */
export function loadSnapshot(p: Project, rev = 0): void {
  const tracks: Record<string, TrackState> = {};
  const clips: Record<string, ClipState> = {};
  for (const t of p.timeline.tracks) {
    const { clips: tc, ...header } = t;
    tracks[t.id] = { ...header, clipIds: tc.map((c) => c.id) };
    for (const c of tc) clips[c.id] = { ...c, trackId: t.id };
  }
  setProject(
    reconcile({
      open: true,
      id: p.id,
      name: p.name,
      rev,
      settings: p.settings,
      media: { ...p.media },
      mediaOrder: Object.keys(p.media),
      tracks,
      trackOrder: p.timeline.tracks.map((t) => t.id),
      clips,
      markers: p.timeline.markers,
      groups: p.timeline.groups,
      multicam: p.timeline.multicam ?? [],
      presets: p.presets,
      undoLabel: null,
      redoLabel: null,
      version: project.version + 1,
    }),
  );
}

export function closeMirror(): void {
  setProject(reconcile(empty()));
}

function applyChange(s: ProjectState, c: EntityChange): void {
  switch (c.type) {
    case 'name':
      s.name = c.name;
      break;
    case 'settings':
      s.settings = c.settings;
      break;
    case 'mediaUpsert':
      if (!s.media[c.asset.id]) s.mediaOrder.push(c.asset.id);
      s.media[c.asset.id] = c.asset;
      break;
    case 'mediaRemove':
      delete s.media[c.id];
      s.mediaOrder = s.mediaOrder.filter((m) => m !== c.id);
      break;
    case 'mediaOrder':
      s.mediaOrder = c.ids;
      break;
    case 'trackUpsert':
      if (!s.tracks[c.track.id]) s.trackOrder.push(c.track.id);
      s.tracks[c.track.id] = { ...c.track, clipIds: c.clipIds };
      for (const id of c.clipIds) {
        const clip = s.clips[id];
        if (clip) clip.trackId = c.track.id;
      }
      break;
    case 'trackRemove': {
      const t = s.tracks[c.id];
      if (t) for (const id of t.clipIds) if (s.clips[id]?.trackId === c.id) delete s.clips[id];
      delete s.tracks[c.id];
      s.trackOrder = s.trackOrder.filter((t2) => t2 !== c.id);
      break;
    }
    case 'trackOrder':
      s.trackOrder = c.ids;
      break;
    case 'clipUpsert':
      s.clips[c.clip.id] = { ...c.clip, trackId: c.trackId };
      break;
    case 'clipRemove':
      delete s.clips[c.id];
      break;
    case 'markers':
      s.markers = c.markers;
      break;
    case 'groups':
      s.groups = c.groups;
      break;
    case 'multicam':
      s.multicam = c.groups;
      break;
    case 'presets':
      s.presets = c.presets;
      break;
  }
}

/**
 * Applies an ApplyResult with fine-grained reconciliation so updating a single
 * clip property (e.g. dragging an adjustment slider) preserves proxy identity
 * and only notifies subscribers of the exact leaf property that changed.
 * Returns false when a revision gap was detected and the caller must reload a snapshot.
 */
export function applyResult(r: ApplyResult): boolean {
  if (project.rev !== 0 && r.rev !== project.rev + 1) return false;
  batch(() => {
    for (const c of r.changes) {
      if (c.type === 'clipUpsert' && project.clips[c.clip.id]) {
        setProject('clips', c.clip.id, reconcile({ ...c.clip, trackId: c.trackId }));
      } else if (c.type === 'mediaUpsert' && project.media[c.asset.id]) {
        setProject('media', c.asset.id, reconcile(c.asset));
      } else if (c.type === 'trackUpsert' && project.tracks[c.track.id]) {
        const nextTrack = { ...c.track, clipIds: c.clipIds };
        setProject('tracks', c.track.id, reconcile(nextTrack));
        for (const id of c.clipIds) {
          if (project.clips[id] && project.clips[id]?.trackId !== c.track.id) {
            setProject('clips', id, 'trackId', c.track.id);
          }
        }
      } else {
        setProject(
          produce((s) => {
            applyChange(s, c);
          }),
        );
      }
    }
    setProject({
      rev: r.rev,
      undoLabel: r.undoLabel,
      redoLabel: r.redoLabel,
      version: project.version + 1,
    });
  });
  return true;
}

// ---- derived helpers (imperative reads) ----

export const trackList = (): TrackState[] =>
  project.trackOrder.map((id) => project.tracks[id]).filter((t): t is TrackState => !!t);

export function clipsOf(trackId: string): ClipState[] {
  const t = project.tracks[trackId];
  if (!t) return [];
  return t.clipIds.map((id) => project.clips[id]).filter((c): c is ClipState => !!c);
}

export function mainTrack(): TrackState | undefined {
  return trackList().find((t) => t.isMain);
}

export function duration(): number {
  let end = 0;
  for (const c of Object.values(project.clips)) end = Math.max(end, c.start + c.duration);
  return end;
}

export const fps = (): { num: number; den: number } => project.settings?.fps ?? { num: 30, den: 1 };

export function isMediaUsed(mediaId: string): boolean {
  return Object.values(project.clips).some((c) => c.kind.type === 'media' && c.kind.media === mediaId);
}
