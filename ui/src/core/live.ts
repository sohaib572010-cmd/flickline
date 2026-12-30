// Live edits: a running gesture (drag, slider, typing) is drawn at once from
// local overrides and rendered by the backend as "project + gesture", while
// the project itself stays untouched. On release exactly one command is
// committed, which is one undo step.
import { batch, createSignal } from 'solid-js';
import { createStore, produce } from 'solid-js/store';
import { api } from './ipc';
import type { Clip, ClipPlacement, Command, LiveReply, LiveTrack } from './ipc/model';
import { noteStep } from './latency';
import { getPath } from './path';
import { receive, serial } from './sync';
import { toast } from './store/ui';
import type { ClipState } from './store/project';

/** Values shown instead of the stored ones: clip id → dotted path → value. */
export type Overrides = Record<string, Record<string, unknown>>;

/** What a gesture looks like right now. Commands describe the whole gesture. */
export interface LiveStep {
  commands: Command[];
  overrides?: Overrides;
}

export interface LiveEdit {
  readonly id: number;
  /** True once committed or cancelled; later updates are ignored. */
  readonly closed: boolean;
  /** Replaces the gesture's commands; overrides are drawn in the same frame. */
  update(commands: Command[], opts?: { overrides?: Overrides; layout?: boolean; previewTime?: number }): void;
  /** Ends the gesture; resolves when the store holds the result. */
  commit(commands?: Command[]): Promise<boolean>;
  cancel(): void;
}

export interface LiveOptions {
  /**
   * `drag` (default): Esc and losing the window cancel it.
   * `text`: the window losing focus keeps what was typed; Esc is up to the editor.
   * `preview`: a look at something under the pointer; anything else ends it without a trace.
   */
  kind?: 'drag' | 'text' | 'preview';
  /** Called once when the gesture ends, also when something else ended it. */
  onEnd?: (how: 'commit' | 'cancel') => void;
  /** The backend's answer to the newest step (its layout is already shown). */
  onReply?: (r: LiveReply) => void;
}

/** The timeline as the gesture would leave it, compared with the store. */
export interface Preview {
  /** Clips that moved, changed length or are new. */
  placements: Map<string, ClipPlacement>;
  /** New clips, and those changed otherwise than by moving. */
  changed: Map<string, Clip>;
  removed: Set<string>;
  /** Top to bottom, if there are others than in the store. */
  tracks: LiveTrack[] | null;
}

interface Layer {
  id: number;
  overrides: Overrides;
  preview: Preview | null;
}

interface LiveState {
  id: number | null;
  overrides: Overrides;
}

export const [live, setLive] = createStore<LiveState>({ id: null, overrides: {} });

const [preview, setPreview] = createSignal<Preview | null>(null);
/** What the running gesture does to the timeline (`null`: nothing). */
export const livePreview = preview;

const [version, setVersion] = createSignal(0);
/** Changes with every visible step (redraw signal for canvases). */
export const liveVersion = version;

interface Open extends LiveEdit {
  kind: 'drag' | 'text' | 'preview';
}

// The running gesture, plus gestures whose commit is still on its way: their
// values stay on screen until the store has them.
let open: Open | null = null;
let layers: Layer[] = [];
// Ids grow across page reloads too: the backend ignores ids it already closed.
let lastId = Math.floor(Date.now() / 1000) - 1_760_000_000;
let lastSeq = 0;

/** The newest gesture step sent to the backend (see `DrawInfo.live`). */
export const liveSeq = (): number => lastSeq;

function assign<T>(target: Record<string, T>, next: Record<string, T>): void {
  for (const k of Object.keys(target)) if (!(k in next)) delete target[k];
  for (const [k, v] of Object.entries(next)) if (target[k] !== v) target[k] = v;
}

/** Publishes the merged layers to the `live` store. */
function show(): void {
  const overrides: Overrides = {};
  for (const l of layers) {
    for (const [clip, values] of Object.entries(l.overrides)) overrides[clip] = { ...overrides[clip], ...values };
  }
  batch(() => {
    setPreview(layers.findLast((l) => l.preview)?.preview ?? null);
    setVersion((v) => v + 1);
    setLive(
      produce((s) => {
        s.id = open?.id ?? null;
        for (const k of Object.keys(s.overrides)) if (!(k in overrides)) delete s.overrides[k];
        for (const [clip, values] of Object.entries(overrides)) {
          const cur = s.overrides[clip];
          if (cur) assign(cur, values);
          else s.overrides[clip] = values;
        }
      }),
    );
  });
}

const message = (e: unknown): string => String(e).replace(/^Error: /, '');

/** Starts a gesture. Any other open gesture is finished first. */
export function beginLive(label: string, opts: LiveOptions = {}): LiveEdit {
  void finishLive();
  const id = ++lastId;
  const layer: Layer = { id, overrides: {}, preview: null };
  type Step = { commands: Command[]; layout: boolean; previewTime: number | null; at: number };
  let commands: Command[] = [];
  let next: Step | null = null;
  let busy = false;
  let closed = false;

  // One step under way, one waiting: the preview is never more than one round
  // trip behind the pointer, however fast the events come.
  const send = (): void => {
    const s = next;
    if (!s || busy || closed) return;
    next = null;
    busy = true;
    const seq = ++lastSeq;
    noteStep(seq, s.at);
    void api()
      .liveUpdate(id, seq, s.commands, s.layout, s.previewTime)
      .then((r) => {
        if (closed || r.superseded) return;
        const l = r.layout;
        if (l) {
          layer.preview = {
            placements: new Map(l.placements.map((p) => [p.id, p])),
            changed: new Map(l.changed.map((c) => [c.id, c])),
            removed: new Set(l.removed),
            tracks: l.tracks,
          };
          show();
        }
        opts.onReply?.(r);
      })
      .catch(() => undefined)
      .finally(() => {
        busy = false;
        send();
      });
  };
  const drop = (): void => {
    layers = layers.filter((l) => l !== layer);
    show();
  };
  const close = (how: 'commit' | 'cancel'): void => {
    closed = true;
    next = null;
    if (open === edit) open = null;
    opts.onEnd?.(how);
  };

  const edit: Open = {
    id,
    kind: opts.kind ?? 'drag',
    get closed() {
      return closed;
    },
    update(cmds, o = {}) {
      if (closed) return;
      commands = cmds;
      layer.overrides = o.overrides ?? {};
      next = { commands: cmds, layout: !!o.layout, previewTime: o.previewTime ?? null, at: performance.now() };
      show();
      send();
    },
    commit(final) {
      if (closed) return Promise.resolve(false);
      const cmds = final ?? commands;
      if (!cmds.length) {
        edit.cancel();
        return Promise.resolve(true);
      }
      close('commit');
      return serial(async () => {
        try {
          await receive(await api().liveCommit(id, label, cmds), drop);
          return true;
        } catch (e) {
          drop();
          toast(message(e), 'error');
          return false;
        }
      });
    },
    cancel() {
      if (closed) return;
      close('cancel');
      drop();
      void api()
        .liveCancel(id)
        .catch(() => undefined);
    },
  };
  open = edit;
  layers.push(layer);
  setLive('id', id);
  return edit;
}

/** Commits the open gesture, if any: every other edit starts from its result. */
export function finishLive(): Promise<unknown> {
  if (open?.kind === 'preview') open.cancel();
  return open?.commit() ?? Promise.resolve();
}

export const liveIsOpen = (): boolean => open !== null;

// ---------------------------------------------------------------- key bursts

const BURST_MS = 500;
interface Burst {
  key: unknown;
  edit: LiveEdit;
  timer: ReturnType<typeof setTimeout>;
}
let burst: Burst | null = null;

/**
 * A gesture made of single key presses: repeated calls with the same `key`
 * continue it, and it is committed 500 ms after the last one.
 */
export function burstLive(key: unknown, label: string): { edit: LiveEdit; fresh: boolean } {
  const cur = burst;
  if (cur) clearTimeout(cur.timer);
  const fresh = !cur || cur.key !== key || cur.edit.closed;
  const edit = !fresh ? cur.edit : beginLive(label, { kind: 'text' });
  burst = { key, edit, timer: setTimeout(() => endBurst(key), BURST_MS) };
  return { edit, fresh };
}

/** Commits the burst of `key` now (the control lost focus). */
export function endBurst(key: unknown): void {
  const cur = burst;
  if (!cur || cur.key !== key) return;
  clearTimeout(cur.timer);
  burst = null;
  void cur.edit.commit();
}

// ---------------------------------------------------------------- reading

/** The value to show: the running gesture's, or the stored one. */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- names the type of a dotted path
export function liveValue<T>(clip: Pick<ClipState, 'id'>, path: string): T | undefined {
  const o = live.overrides[clip.id];
  if (o && path in o) return o[path] as T;
  return getPath(clip, path) as T | undefined;
}

/** An object as shown: the stored one with the gesture's changes inside it. */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- names the type of a dotted path
export function liveObject<T extends object>(clip: Pick<ClipState, 'id'>, path: string): T {
  const base = liveValue<T>(clip, path) as T;
  const o = live.overrides[clip.id];
  const inner = o ? Object.keys(o).filter((k) => k.startsWith(`${path}.`)) : [];
  if (!o || !inner.length) return base;
  const out = { ...base } as Record<string, unknown>;
  for (const k of inner) {
    const keys = k.slice(path.length + 1).split('.');
    const last = keys.pop() ?? '';
    let at = out;
    for (const seg of keys) at = at[seg] = { ...(at[seg] as Record<string, unknown> | undefined) };
    at[last] = o[k];
  }
  return out as T;
}

/** The running gesture's value alone (`undefined`: not being edited). */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- names the type of a dotted path
export function liveOnly<T>(clipId: string, path: string): T | undefined {
  return live.overrides[clipId]?.[path] as T | undefined;
}

export function mergeSteps(...steps: LiveStep[]): LiveStep {
  const overrides: Overrides = {};
  for (const s of steps)
    for (const [id, v] of Object.entries(s.overrides ?? {})) overrides[id] = { ...overrides[id], ...v };
  return { commands: steps.flatMap((s) => s.commands), overrides };
}

/** Test hook: forgets gestures of an earlier test. */
export function resetLive(): void {
  batch(() => {
    open = null;
    layers = [];
    show();
  });
}

if (typeof window !== 'undefined') {
  // A gesture never outlives the window's focus.
  window.addEventListener('blur', () => {
    if (open?.kind === 'text') void open.commit();
    else open?.cancel();
  });
  // Esc abandons a drag, whatever has the focus, and does nothing else.
  window.addEventListener(
    'keydown',
    (e) => {
      if (e.key !== 'Escape' || open?.kind !== 'drag') return;
      e.preventDefault();
      e.stopImmediatePropagation();
      open.cancel();
    },
    true,
  );
}
