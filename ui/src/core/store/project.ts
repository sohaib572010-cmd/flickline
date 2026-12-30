// Normalized mirror of the Rust project (ADR-0005), updated by revisioned
// entity patches. Reads are cheap; hot paths (timeline canvas) read the store
// imperatively inside their render loops.
import { batch, createMemo, createRoot, on } from 'solid-js';
import { createStore, produce, reconcile } from 'solid-js/store';
import type {
  ApplyResult,
  Clip,
  ClipGroup,
  MulticamGroup,
  EntityChange,
  Bin,
  Marker,
  MediaAsset,
  Preset,
  Project,
  ProjectSettings,
  ProjectSnapshot,
  ScopeStep,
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
  bins: Bin[];
  notes: string;
  /** The compound clips that lead to the open timeline; empty = the project's own. */
  scope: ScopeStep[];
  /** Files that clips outside the open compound clip use. */
  usedOutside: string[];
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
  bins: [],
  notes: '',
  scope: [],
  usedOutside: [],
  undoLabel: null,
  redoLabel: null,
  version: 0,
});

export const [project, setProject] = createStore<ProjectState>(empty());

/** Replaces the mirror with a full snapshot (or a freshly opened project). */
export function loadSnapshot(from: Project | ProjectSnapshot): void {
  const full: ProjectSnapshot =
    'project' in from ? from : { project: from, rev: 0, undoLabel: null, redoLabel: null, scope: [] };
  const p = full.project;
  const tracks: Record<string, TrackState> = {};
  const clips: Record<string, ClipState> = {};
  for (const t of p.timeline.tracks) {
    const { clips: tc, ...header } = t;
    tracks[t.id] = {
      ...header,
      solo: header.solo ?? false,
      height: header.height ?? null,
      color: header.color ?? null,
      volumeDb: header.volumeDb ?? 0,
      pan: header.pan ?? 0,
      audioFx: header.audioFx ?? [],
      duck: header.duck ?? null,
      clipIds: tc.map((c) => c.id),
    };
    for (const c of tc) clips[c.id] = { ...c, trackId: t.id };
  }
  setProject(
    reconcile({
      open: true,
      id: p.id,
      name: p.name,
      rev: full.rev,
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
      bins: p.bins ?? [],
      notes: p.notes ?? '',
      scope: full.scope ?? [],
      usedOutside: full.scope?.length ? project.usedOutside : [],
      undoLabel: full.undoLabel,
      redoLabel: full.redoLabel,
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
    case 'bins':
      s.bins = c.bins;
      break;
    case 'notes':
      s.notes = c.notes;
      break;
  }
}

/**
 * Applies an ApplyResult with fine-grained reconciliation so updating a single
 * clip property (e.g. dragging an adjustment slider) preserves proxy identity
 * and only notifies subscribers of the exact leaf property that changed.
 * Returns false when an earlier revision is still missing. A result the store
 * already holds (an edit without effect, a repeated patch) is a success.
 */
export function applyResult(r: ApplyResult): boolean {
  if (r.rev <= project.rev) return true;
  if (r.rev !== project.rev + 1) return false;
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

/** Adds the files a clip shows, also inside a compound clip. */
export function collectMedia(k: Clip['kind'], into: Set<string>): void {
  if (k.type === 'media') into.add(k.media);
  else if (k.type === 'sticker' && k.media) into.add(k.media);
  else if (k.type === 'compound')
    for (const t of k.timeline.tracks) for (const c of t.clips) collectMedia(c.kind, into);
}

/** Values over all clips, computed once per revision (not per reader, and
 * without subscribing to every clip). */
const totals = createRoot(() =>
  createMemo(
    on([() => project.rev, () => project.id], () => {
      let end = 0;
      const media = new Set<string>();
      for (const c of Object.values(project.clips)) {
        end = Math.max(end, c.start + c.duration);
        collectMedia(c.kind, media);
      }
      return { end, media };
    }),
  ),
);

export const duration = (): number => totals().end;

export const fps = (): { num: number; den: number } => project.settings?.fps ?? { num: 30, den: 1 };

export function isMediaUsed(mediaId: string): boolean {
  return totals().media.has(mediaId) || project.usedOutside.includes(mediaId);
}
