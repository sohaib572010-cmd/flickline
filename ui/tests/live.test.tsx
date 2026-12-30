/// <reference types="node" />
// Live edits (core/live.ts) against the real Rust model (WASM).
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render } from '@solidjs/testing-library';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { MockBackend } from '../src/core/ipc/mock';
import { setBackend } from '../src/core/ipc';
import { addText, run, settled, undo } from '../src/core/actions';
import { beginLive, live, liveIsOpen, liveValue, resetLive } from '../src/core/live';
import { applyExternalPatch } from '../src/core/sync';
import { startTyping } from '../src/core/typing';
import { getPath } from '../src/core/path';
import { animCommand } from '../src/core/props';
import { loadSnapshot, project, type ClipState } from '../src/core/store/project';
import { setPlayhead } from '../src/core/store/playback';
import { setUi, ui } from '../src/core/store/ui';
import { AnimRow, NumRow } from '../src/features/inspector/rows';
import { FLICKS_PER_SECOND as S } from '../src/core/time';
import type { ApplyResult, Command } from '../src/core/ipc/model';

let api: MockBackend;
const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const POS = 'kind.visual.position';
const OPACITY = 'kind.visual.opacity';

beforeAll(async () => {
  api = await MockBackend.create(readFileSync(resolve(import.meta.dirname, '../src/core/wasm/cl_wasm_bg.wasm')));
});

const text = (): ClipState => {
  const c = Object.values(project.clips).find((x) => x.kind.type === 'text');
  if (!c) throw new Error('no text clip');
  return c;
};
const stored = (path: string): unknown => getPath(text(), path);

beforeEach(async () => {
  vi.restoreAllMocks();
  setBackend(api);
  resetLive();
  const p = await api.createProject('live');
  loadSnapshot(await api.openProject(p.id));
  await addText('Hello');
  setPlayhead(0);
});

const move = (x: number): Command[] => [animCommand(text(), POS, { x, y: 0 }, 0)];
const show = (e: ReturnType<typeof beginLive>, x: number): void =>
  e.update(move(x), { overrides: { [text().id]: { [POS]: { x, y: 0 } } } });

describe('live edits', () => {
  it('makes one revision and one undo step out of a long drag', async () => {
    const rev = project.rev;
    const e = beginLive('Move');
    for (let i = 1; i <= 200; i++) {
      show(e, i / 400);
      if (i % 10 === 0) await sleep(0);
    }
    expect(project.rev).toBe(rev);
    expect(liveValue<{ x: number }>(text(), POS)?.x).toBe(0.5);
    await e.commit();
    expect(project.rev).toBe(rev + 1);
    expect(project.undoLabel).toBe('Move');
    expect(stored(`${POS}.base`)).toEqual({ x: 0.5, y: 0 });
    expect(live.overrides).toEqual({});
    await undo();
    expect(stored(`${POS}.base`)).toEqual({ x: 0, y: 0 });
  });

  it('Esc leaves no trace and is not passed on', async () => {
    const rev = project.rev;
    const onKey = vi.fn();
    document.body.addEventListener('keydown', onKey);
    const e = beginLive('Move');
    show(e, 0.3);
    fireEvent.keyDown(document.body, { key: 'Escape' });
    expect(onKey).not.toHaveBeenCalled();
    show(e, 0.4);
    await e.commit();
    await settled();
    expect(project.rev).toBe(rev);
    expect(live.overrides).toEqual({});
    expect(liveIsOpen()).toBe(false);
    document.body.removeEventListener('keydown', onKey);
  });

  it('ignores an update that arrives after the commit', async () => {
    const real = api.liveUpdate.bind(api);
    vi.spyOn(api, 'liveUpdate').mockImplementation(async (...a) => {
      await sleep(30);
      return real(...a);
    });
    const e = beginLive('Move');
    show(e, 0.1);
    show(e, 0.9);
    await e.commit(move(0.2));
    await sleep(60);
    expect(stored(`${POS}.base`)).toEqual({ x: 0.2, y: 0 });
    const f = await api.evaluate(0);
    const layer = f.layers.find((l) => l.type === 'visual');
    expect(layer?.type === 'visual' && layer.transform.position.x).toBeCloseTo(0.2);
  });

  it('keeps one update under way and only the newest one waiting', async () => {
    const real = api.liveUpdate.bind(api);
    const spy = vi.spyOn(api, 'liveUpdate').mockImplementation(async (...a) => {
      await sleep(5);
      return real(...a);
    });
    const e = beginLive('Move');
    for (let i = 1; i <= 50; i++) show(e, i / 100);
    await sleep(30);
    expect(spy).toHaveBeenCalledTimes(2);
    expect(JSON.stringify(spy.mock.calls[1]?.[2])).toContain('0.5');
    e.cancel();
  });

  it('shows no old value between release and reply', async () => {
    const real = api.liveCommit.bind(api);
    vi.spyOn(api, 'liveCommit').mockImplementation(async (...a) => {
      await sleep(20);
      return real(...a);
    });
    const e = beginLive('Move');
    show(e, 0.4);
    const done = e.commit();
    const seen = new Set<number>();
    for (let i = 0; i < 12; i++) {
      const v = liveValue<{ x?: number; base?: { x: number } }>(text(), POS);
      seen.add(v?.x ?? v?.base?.x ?? NaN);
      await sleep(4);
    }
    await done;
    expect([...seen]).toEqual([0.4]);
  });

  it('a failed commit drops the preview and says so once', async () => {
    vi.spyOn(api, 'liveCommit').mockRejectedValue(new Error('no'));
    setUi('toast', null);
    const e = beginLive('Move');
    show(e, 0.4);
    expect(await e.commit()).toBe(false);
    expect(live.overrides).toEqual({});
    expect(ui.toast?.text).toContain('no');
  });

  it('losing the window cancels a drag and keeps typing', async () => {
    const drag = beginLive('Move');
    show(drag, 0.4);
    window.dispatchEvent(new Event('blur'));
    await settled();
    expect(stored(`${POS}.base`)).toEqual({ x: 0, y: 0 });
    const typing = startTyping(text().id, 'kind.content');
    typing.input('Hello you');
    window.dispatchEvent(new Event('blur'));
    await settled();
    expect(stored('kind.content')).toBe('Hello you');
  });

  it('a background change during a drag survives undo', async () => {
    const e = beginLive('Move');
    show(e, 0.4);
    const r = await api.apply({ type: 'renameProject', name: 'Renamed' });
    applyExternalPatch(r);
    show(e, 0.5);
    await e.commit();
    expect(project.name).toBe('Renamed');
    await undo();
    expect(project.name).toBe('Renamed');
    expect(stored(`${POS}.base`)).toEqual({ x: 0, y: 0 });
  });
});

describe('replies out of order', () => {
  it('waits for the earlier one instead of reloading', async () => {
    const snapshot = vi.spyOn(api, 'snapshot');
    const a = await api.apply({ type: 'renameProject', name: 'A' });
    const b: ApplyResult = await api.apply({ type: 'renameProject', name: 'B' });
    applyExternalPatch(b);
    expect(project.name).not.toBe('B');
    applyExternalPatch(a);
    await sleep(0);
    expect(project.name).toBe('B');
    expect(project.rev).toBe(b.rev);
    expect(snapshot).not.toHaveBeenCalled();
  });

  it('reloads with revision and undo labels when one is lost', async () => {
    await api.apply({ type: 'renameProject', name: 'A' });
    const b = await api.apply({ type: 'renameProject', name: 'B' });
    applyExternalPatch(b);
    await sleep(220);
    expect(project.name).toBe('B');
    expect(project.rev).toBe(b.rev);
    expect(project.undoLabel).not.toBeNull();
  });
});

describe('typing', () => {
  it('groups by pauses and never splits a composition', async () => {
    vi.useFakeTimers();
    try {
      const id = text().id;
      const t = startTyping(id, 'kind.content');
      const revs: number[] = [];
      const wait = async (ms: number): Promise<void> => {
        await vi.advanceTimersByTimeAsync(ms);
        await settled();
        revs.push(project.rev);
      };
      const r0 = project.rev;
      t.input('Hello w');
      await wait(400); // inside a word: too short
      t.input('Hello wo ');
      await wait(350); // after a word
      t.composing(true);
      t.input('Hello wo か');
      await wait(5000);
      t.composing(false);
      t.input('Hello wo 書');
      await wait(1100);
      expect(revs.map((r) => r - r0)).toEqual([0, 1, 1, 2]);
      expect(stored('kind.content')).toBe('Hello wo 書');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('inspector controls', () => {
  it('commits arrow keys on a slider as one step', async () => {
    const r = render(() => <AnimRow clip={text()} path={OPACITY} label="Opacity" min={0} max={100} step={1} k={100} />);
    const slider = r.getByRole('slider');
    const rev = project.rev;
    for (let i = 0; i < 5; i++) fireEvent.keyDown(slider, { key: 'ArrowLeft' });
    expect(slider.getAttribute('aria-valuenow')).toBe('95');
    expect(project.rev).toBe(rev);
    fireEvent.blur(slider);
    await settled();
    expect(project.rev).toBe(rev + 1);
    expect(stored(`${OPACITY}.base`)).toBeCloseTo(0.95);
    await undo();
    // Nothing keeps showing the old gesture's value.
    expect(slider.getAttribute('aria-valuenow')).toBe('100');
    r.unmount();
  });

  it('leaving a number field unchanged is not an edit', async () => {
    const r = render(() => <NumRow clip={text()} path="kind.style.fontSize" label="Size" min={8} max={400} />);
    const input = r.container.querySelector('input');
    if (!input) throw new Error('no field');
    const rev = project.rev;
    fireEvent.focus(input);
    fireEvent.blur(input);
    await settled();
    expect(project.rev).toBe(rev);
    fireEvent.focus(input);
    fireEvent.input(input, { target: { value: '64' } });
    fireEvent.blur(input);
    await settled();
    expect(project.rev).toBe(rev + 1);
    expect(stored('kind.style.fontSize')).toBe(64);
    r.unmount();
  });

  it('keeps a keyframed value on the frame where the drag began', async () => {
    const id = text().id;
    await run({ type: 'setKeyframe', clip: id, path: OPACITY, t: 0, value: 1, interp: null });
    await run({ type: 'setKeyframe', clip: id, path: OPACITY, t: 2 * S, value: 0.5, interp: null });
    setPlayhead(S);
    const { gesture } = await import('../src/features/inspector/rows');
    const { animStep } = await import('../src/core/props');
    const r = render(() => {
      const g = gesture(
        () => 'Opacity',
        (at, v: number) => animStep(text(), OPACITY, v, at),
      );
      g.start();
      g.send(0.2);
      setPlayhead(1.5 * S);
      g.send(0.3);
      g.end();
      return <span />;
    });
    await settled();
    const ks = stored(`${OPACITY}.keyframes`) as { t: number; value: number }[];
    expect(ks.map((k) => k.t)).toEqual([0, S, 2 * S]);
    expect(ks[1]?.value).toBeCloseTo(0.3);
    r.unmount();
  });
});
