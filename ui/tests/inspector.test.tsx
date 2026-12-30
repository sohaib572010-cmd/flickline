// Inspector logic and primitives (PLAN §16.4, §21.2).
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render } from '@solidjs/testing-library';
import { createSignal } from 'solid-js';
import { dragRect, fitRatio } from '../src/core/crop';
import { moveItem } from '../src/features/inspector/panels';
import { colorOf, hexOf } from '../src/core/color';
import { allKeyframeTimes } from '../src/core/props';
import { PropertyRow } from '../src/components/PropertyRow';
import { Slider } from '../src/components/Slider';
import { NumberField } from '../src/components/NumberField';
import { setBackend } from '../src/core/ipc';
import type { Backend } from '../src/core/ipc/backend';
import type { ApplyResult, Clip } from '../src/core/ipc/model';
import { run, settled } from '../src/core/actions';
import { beginLive } from '../src/core/live';
import { AdjustPanel } from '../src/features/inspector/panels';
import { AssetPanel } from '../src/features/assets/AssetPanel';
import { applyResult, loadSnapshot, project } from '../src/core/store/project';
import { setUi, ui } from '../src/core/store/ui';
import type { MediaAsset, Project } from '../src/core/ipc/model';

describe('crop geometry', () => {
  const unit = { x: 0, y: 0, w: 1, h: 1 };
  it('fits a ratio inside the frame, centred', () => {
    // 16:9 source cropped to 1:1 -> normalized width = 9/16.
    const r = fitRatio(unit, 1, 16 / 9);
    expect(r.h).toBeCloseTo(1);
    expect(r.w).toBeCloseTo(9 / 16);
    expect(r.x).toBeCloseTo((1 - 9 / 16) / 2);
  });
  it('moves within bounds', () => {
    const r = dragRect({ x: 0.2, y: 0.2, w: 0.5, h: 0.5 }, 'move', 0.9, -0.9, null, 1);
    expect(r).toEqual({ x: 0.5, y: 0, w: 0.5, h: 0.5 });
  });
  it('resizes from a corner keeping the opposite corner fixed', () => {
    const r = dragRect(unit, 'nw', 0.25, 0.5, null, 1);
    expect(r.x).toBeCloseTo(0.25);
    expect(r.y).toBeCloseTo(0.5);
    expect(r.x + r.w).toBeCloseTo(1);
    expect(r.y + r.h).toBeCloseTo(1);
  });
  it('honours a locked aspect and stays inside the frame', () => {
    const r = dragRect(unit, 'se', -0.2, -0.6, 1, 2); // 2:1 source, square crop
    expect((r.w * 2) / r.h).toBeCloseTo(1);
    expect(r.x).toBe(0);
    expect(r.y).toBe(0);
    expect(r.x + r.w).toBeLessThanOrEqual(1);
  });
  it('never collapses below the minimum size', () => {
    const r = dragRect(unit, 'se', -2, -2, null, 1);
    expect(r.w).toBeGreaterThan(0.04);
    expect(r.h).toBeGreaterThan(0.04);
  });
});

describe('inspector helpers', () => {
  it('reorders effect stacks', () => {
    expect(moveItem(['a', 'b', 'c'], 2, 0)).toEqual(['c', 'a', 'b']);
    expect(moveItem(['a', 'b', 'c'], 0, 9)).toEqual(['b', 'c', 'a']);
  });
  it('round-trips colours through hex', () => {
    expect(hexOf(colorOf('#22d3d8'))).toBe('#22d3d8');
    expect(hexOf(undefined)).toBe('#ffffff');
  });
  it('collects keyframe times from every animatable property', () => {
    const clip = {
      kind: {
        type: 'text',
        visual: {
          opacity: { base: 1, keyframes: [{ id: 'k1', t: 30, value: 0 }] },
          position: { base: { x: 0, y: 0 }, keyframes: [{ id: 'k2', t: 10, value: { x: 1, y: 0 } }] },
        },
        effects: [{ params: { speed: { base: 1, keyframes: [{ id: 'k3', t: 20, value: 2 }] } } }],
      },
    } as unknown as Clip;
    expect(allKeyframeTimes(clip)).toEqual([10, 20, 30]);
  });
});

describe('command queue', () => {
  it('applies a gesture before its commit, even when the backend is slow', async () => {
    const log: string[] = [];
    const ok: ApplyResult = { rev: 0, changes: [], dirty: [] } as unknown as ApplyResult;
    const delay = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
    const fake = {
      liveUpdate: async (_id: number, seq: number) => {
        await delay(5);
        log.push('update');
        return { seq, superseded: false, layout: null, error: null };
      },
      apply: async () => {
        await delay(10);
        log.push('apply');
        return ok;
      },
      liveCommit: async (_id: number, label: string) => {
        await delay(2);
        log.push(`commit:${label}`);
        return ok;
      },
      snapshot: () => Promise.reject(new Error('no snapshot')),
    } as unknown as Backend;
    setBackend(fake);
    const flags = (magnet: boolean) => ({ type: 'setEditFlags' as const, flags: { magnet, linkage: true } });
    void run(flags(true), true);
    const drag = beginLive('Drag');
    drag.update([flags(false)]);
    // Any other edit first ends the running gesture.
    void run(flags(false), true);
    expect(drag.closed).toBe(true);
    await settled();
    expect(log.filter((l) => l !== 'update')).toEqual(['apply', 'commit:Drag', 'apply']);
  });
});

describe('PropertyRow', () => {
  it('renders keyframe controls only for animatable rows', () => {
    const plain = render(() => (
      <PropertyRow label="Fade in">
        <span />
      </PropertyRow>
    ));
    expect(plain.queryByLabelText('Toggle keyframe')).toBeNull();
    plain.unmount();
    const onKf = vi.fn();
    const onReset = vi.fn();
    const r = render(() => (
      <PropertyRow label="Scale" keyframe="at" onKeyframe={onKf} onReset={onReset}>
        <span />
      </PropertyRow>
    ));
    fireEvent.click(r.getByLabelText('Toggle keyframe'));
    fireEvent.click(r.getByLabelText('Reset Scale'));
    expect(onKf).toHaveBeenCalledOnce();
    expect(onReset).toHaveBeenCalledOnce();
    expect(r.container.querySelector('.diamond.on')).not.toBeNull();
  });
});

describe('Slider', () => {
  it('steps with the keyboard and clamps', () => {
    const [v, setV] = createSignal(98);
    const seen: number[] = [];
    const r = render(() => (
      <Slider
        value={v()}
        min={0}
        max={100}
        step={5}
        onInput={(n) => {
          seen.push(n);
          setV(n);
        }}
        aria-label="Opacity"
      />
    ));
    const el = r.getByRole('slider');
    fireEvent.keyDown(el, { key: 'ArrowRight' });
    fireEvent.keyDown(el, { key: 'ArrowLeft' });
    expect(seen).toEqual([100, 95]);
    expect(el.getAttribute('aria-valuenow')).toBe('95');
  });
});

describe('NumberField', () => {
  it('commits typed values once, clamped, inside start/end', () => {
    const calls: string[] = [];
    const r = render(() => (
      <NumberField
        value={10}
        min={0}
        max={50}
        onInput={(v) => calls.push(`input:${v}`)}
        onStart={() => calls.push('start')}
        onEnd={() => calls.push('end')}
      />
    ));
    const input = r.container.querySelector('input');
    if (!input) throw new Error('no input');
    fireEvent.focus(input);
    fireEvent.input(input, { target: { value: '80' } });
    fireEvent.blur(input);
    expect(calls).toEqual(['start', 'input:50', 'end']);
  });
  it('ignores invalid text and steps with arrows', () => {
    const calls: number[] = [];
    const r = render(() => <NumberField value={1} step={0.5} onInput={(v) => calls.push(v)} />);
    const input = r.container.querySelector('input');
    if (!input) throw new Error('no input');
    fireEvent.focus(input);
    fireEvent.input(input, { target: { value: 'abc' } });
    fireEvent.blur(input);
    expect(calls).toEqual([]);
    fireEvent.keyDown(input, { key: 'ArrowUp', shiftKey: true });
    expect(calls).toEqual([6]);
  });
});

describe('slider DOM stability & media preview toggle', () => {
  const makeProject = (): { proj: Project; clip: Clip; media: MediaAsset } => {
    const media = {
      id: 'm1',
      name: 'clip.mp4',
      path: '/tmp/clip.mp4',
      relPath: null,
      kind: 'video',
      info: {
        duration: 3_528_000_000,
        width: 1920,
        height: 1080,
        fps: { num: 30, den: 1 },
        rotation: 0,
        hasAudio: true,
        videoCodec: 'h264',
        audioCodec: 'aac',
      },
      contentHash: 'abc',
      status: 'ok',
      proxy: { state: 'none', path: null },
    } as unknown as MediaAsset;
    const anim = (base: number) => ({ base, keyframes: [] });
    const clip = {
      id: 'c1',
      name: 'clip.mp4',
      start: 0,
      duration: 3_528_000_000,
      enabled: true,
      transitionOut: null,
      link: null,
      attachedTo: null,
      kind: {
        type: 'media',
        media: 'm1',
        sourceIn: 0,
        reversed: false,
        freezeFrame: null,
        visual: {
          position: { base: { x: 0, y: 0 }, keyframes: [] },
          scale: { base: { x: 1, y: 1 }, keyframes: [] },
          rotation: anim(0),
          opacity: anim(1),
          blendMode: 'normal',
          flipH: false,
          flipV: false,
          rotate90: 0,
          crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: 'free' },
          motionBlur: 0,
        },
        adjustment: {
          temperature: anim(0),
          tint: anim(0),
          saturation: anim(0),
          exposure: anim(0),
          contrast: anim(0),
          brightness: anim(0),
          highlights: anim(0),
          shadows: anim(0),
          whites: anim(0),
          blacks: anim(0),
          vignette: anim(0),
          sharpen: anim(0),
          clarity: anim(0),
          fade: anim(0),
          grain: anim(0),
          hsl: [],
          curves: { master: [], r: [], g: [], b: [] },
          wheels: { lift: [0, 0, 0], gamma: [0, 0, 0], gain: [0, 0, 0] },
          lut: null,
          lutIntensity: anim(1),
        },
        filter: null,
        effects: [],
      },
    } as unknown as Clip;
    const proj = {
      id: 'p1',
      name: 'Test',
      settings: {
        canvas: { width: 1920, height: 1080, preset: '16:9' },
        fps: { num: 30, den: 1 },
        background: { type: 'color', color: { r: 0, g: 0, b: 0, a: 1 } },
        cover: null,
      },
      media: { m1: media },
      timeline: {
        tracks: [
          {
            id: 't1',
            kind: 'video',
            name: 'Main',
            main: true,
            locked: false,
            hidden: false,
            muted: false,
            clips: [clip],
          },
        ],
        markers: [],
        groups: [],
      },
      presets: [],
      flags: { magnet: true, linkage: true },
    } as unknown as Project;
    return { proj, clip, media };
  };

  it('keeps AdjustPanel slider DOM nodes mounted across clipUpsert patches', () => {
    setBackend({
      kind: 'mock',
      posterUrl: () => null,
      sfxUrl: () => null,
      listCustomStickers: () => Promise.resolve([]),
      listCustomLuts: () => Promise.resolve([]),
    } as unknown as Backend);
    const { proj, clip } = makeProject();
    loadSnapshot({ project: proj, rev: 1, undoLabel: null, redoLabel: null, scope: [] });
    const c1 = project.clips['c1'];
    if (!c1) throw new Error('missing clip c1');
    const r = render(() => <AdjustPanel clip={c1} base="kind.adjustment" />);
    const sliderBefore = r.getByLabelText('Temperature');
    const updated = JSON.parse(JSON.stringify(clip)) as Clip;
    if (updated.kind.type === 'media') {
      updated.kind.adjustment.temperature.base = -25;
    }
    applyResult({
      rev: 2,
      changes: [{ type: 'clipUpsert', trackId: 't1', clip: updated }],
      dirty: [],
    } as unknown as ApplyResult);
    const sliderAfter = r.getByLabelText('Temperature');
    expect(sliderAfter).toBe(sliderBefore);
    expect(sliderAfter.getAttribute('aria-valuenow')).toBe('-25');
    r.unmount();
  });

  it('toggles media source preview on/off on consecutive taps', () => {
    const { proj } = makeProject();
    loadSnapshot({ project: proj, rev: 1, undoLabel: null, redoLabel: null, scope: [] });
    setBackend({
      kind: 'mock',
      posterUrl: () => null,
      sfxUrl: () => null,
      listCustomStickers: () => Promise.resolve([]),
      listCustomLuts: () => Promise.resolve([]),
    } as unknown as Backend);
    setUi('leftTab', 'import');
    setUi('sourcePreviewId', null);
    setUi('mediaSelection', []);

    const r = render(() => <AssetPanel />);
    const card = r.container.querySelector('.acard.media');
    if (!card) throw new Error('expected media card');
    fireEvent.click(card);
    expect(ui.sourcePreviewId).toBe('m1');
    fireEvent.click(card);
    expect(ui.sourcePreviewId).toBeNull();
    expect(ui.mediaSelection).toEqual([]);
    r.unmount();
  });
});
