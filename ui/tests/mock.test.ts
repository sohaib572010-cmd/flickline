/// <reference types="node" />
// Integration: the UI's mock backend driving the real Rust model (WASM).
import { beforeAll, describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { MockBackend } from '../src/core/ipc/mock';
import { setBackend } from '../src/core/ipc';
import { applyResult, clipsOf, loadSnapshot, mainTrack, project } from '../src/core/store/project';
import { newMediaClip } from '../src/core/clips';
import type { MediaAsset } from '../src/core/ipc/model';
import { FLICKS_PER_SECOND } from '../src/core/time';

let api: MockBackend;
const S = FLICKS_PER_SECOND;

beforeAll(async () => {
  // jsdom rewrites import.meta.url to http://, so resolve from the module directory.
  const wasm = readFileSync(resolve(import.meta.dirname, '../src/core/wasm/cl_wasm_bg.wasm'));
  api = await MockBackend.create(wasm);
  setBackend(api);
});

const asset = (id: string, secs: number): MediaAsset => ({
  id,
  name: `${id}.mp4`,
  path: '/x.mp4',
  relPath: null,
  kind: 'video',
  contentHash: id,
  status: 'ok',
  proxy: { path: null, progress: null },
  info: {
    duration: secs * S,
    container: 'mp4',
    fileSize: 1,
    hasVideo: true,
    width: 1920,
    height: 1080,
    fps: { num: 30, den: 1 },
    vfr: false,
    rotation: 0,
    videoCodec: 'h264',
    pixFmt: null,
    bitDepth: 8,
    color: { matrix: 'Bt709', range: 'Limited', transfer: 'Bt709' },
    hasAudio: true,
    audioCodec: 'aac',
    sampleRate: 48000,
    channels: 2,
    frames: null,
  },
});

describe('mock backend + WASM model', () => {
  it('runs edits, undo and patches end to end', async () => {
    const p = await api.createProject('Test');
    loadSnapshot(await api.openProject(p.id));
    const a = asset('0195f000-0000-7000-8000-00000000000a', 10);
    expect(applyResult(await api.apply({ type: 'importMedia', assets: [a] }))).toBe(true);
    const c1 = newMediaClip(project.media[a.id] ?? a);
    const c2 = newMediaClip(a);
    expect(applyResult(await api.apply({ type: 'insertClips', at: 0, track: { type: 'main' }, clips: [c1, c2] }))).toBe(
      true,
    );
    const main = mainTrack();
    expect(main).toBeDefined();
    expect(clipsOf(main?.id ?? '').map((c) => c.start)).toEqual([0, 10 * S]);
    expect(applyResult(await api.apply({ type: 'split', time: 4 * S, scope: { type: 'main' } }))).toBe(true);
    expect(clipsOf(main?.id ?? '')).toHaveLength(3);
    expect(project.undoLabel).toBe('Split');
    expect(applyResult(await api.undo())).toBe(true);
    expect(clipsOf(main?.id ?? '')).toHaveLength(2);
    // Magnet ripple delete keeps the main track gapless.
    expect(applyResult(await api.apply({ type: 'deleteClips', ids: [c1.id], ripple: false }))).toBe(true);
    expect(clipsOf(main?.id ?? '')[0]?.start).toBe(0);
    // Invalid edits are rejected without changing state.
    await expect(api.apply({ type: 'removeTrack', id: main?.id ?? '' })).rejects.toBeDefined();
    const f = await api.evaluate(2 * S);
    expect(f.layers).toHaveLength(1);
    // Mirror equals the model snapshot.
    const snap = (await api.snapshot()).project;
    expect(snap.timeline.tracks.flatMap((t) => t.clips.map((c) => c.id))).toEqual(Object.keys(project.clips));
  });
});
