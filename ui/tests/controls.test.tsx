/// <reference types="node" />
// Every inspector primitive, and edits of many clips at once, against the real model (WASM).
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { createSignal } from 'solid-js';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { ColorPicker } from '../src/components/ColorPicker';
import { Checkbox, Dialog, Menu, Section, Select, Tabs, Toggle } from '../src/components/Controls';
import { NumberField } from '../src/components/NumberField';
import { PropertyRow } from '../src/components/PropertyRow';
import { Slider } from '../src/components/Slider';
import { addText, copyAttributes, removeAttributes, settled, undo } from '../src/core/actions';
import { attrMask } from '../src/core/clips';
import { colorOf, colorsIn } from '../src/core/color';
import { MockBackend } from '../src/core/ipc/mock';
import { setBackend } from '../src/core/ipc';
import { resetLive } from '../src/core/live';
import { getPath } from '../src/core/path';
import { setAnimAll, toggleKeyframe } from '../src/core/props';
import { onClockSync, panelTime, playhead, setPlayhead } from '../src/core/store/playback';
import { loadSnapshot, project, type ClipState } from '../src/core/store/project';
import { setUi, ui } from '../src/core/store/ui';
import { FLICKS_PER_SECOND as S } from '../src/core/time';
import { AttributesDialog, openRemoveAttributes } from '../src/features/AttributesDialog';
import { rowMenu } from '../src/features/inspector/rowMenu';
import {
  AnimRow,
  BoolRow,
  ColorRow,
  NumRow,
  ScaleRow,
  SelectRow,
  StepRow,
  Vec2Row,
} from '../src/features/inspector/rows';

const V = 'kind.visual';
let api: MockBackend;
beforeAll(async () => {
  api = await MockBackend.create(readFileSync(resolve(import.meta.dirname, '../src/core/wasm/cl_wasm_bg.wasm')));
});
beforeEach(async () => {
  setBackend(api);
  resetLive();
  const p = await api.createProject('controls');
  loadSnapshot(await api.openProject(p.id));
  setPlayhead(0);
});
afterEach(cleanup);

const clips = (): ClipState[] => Object.values(project.clips);
const first = (): ClipState => {
  const c = clips()[0];
  if (!c) throw new Error('no clip');
  return c;
};
const at = (c: ClipState, path: string): unknown => getPath(c, path);
const drag = (el: Element, ...xs: number[]): void => {
  fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 0 });
  for (const x of xs) fireEvent.pointerMove(el, { pointerId: 1, clientX: x });
  fireEvent.pointerUp(el, { pointerId: 1, clientX: xs.at(-1) ?? 0 });
};

describe('primitives write only when something changed', () => {
  it('number field: focus, blur, Enter and the same number are no edits', () => {
    const calls = vi.fn();
    const r = render(() => (
      <NumberField value={12} aria-label="n" unit="px" onInput={calls} onStart={calls} onEnd={calls} />
    ));
    const el = r.getByLabelText('n');
    fireEvent.focus(el);
    fireEvent.blur(el);
    fireEvent.focus(el);
    fireEvent.input(el, { target: { value: '12' } });
    fireEvent.keyDown(el, { key: 'Enter' });
    fireEvent.blur(el);
    // A click on the unit without movement.
    drag(r.getByText('px'), 0);
    expect(calls).not.toHaveBeenCalled();
  });
  it('slider: keys at the end of the range are no edits; the wheel needs the focus', () => {
    const calls = vi.fn();
    const r = render(() => <Slider value={100} min={0} max={100} onInput={calls} onEnd={calls} aria-label="s" />);
    const el = r.getByRole('slider');
    fireEvent.keyDown(el, { key: 'ArrowRight' });
    fireEvent.keyDown(el, { key: 'End' });
    fireEvent.blur(el);
    fireEvent.wheel(el, { deltaY: 100 });
    expect(calls).not.toHaveBeenCalled();
    el.focus();
    fireEvent.wheel(el, { deltaY: 100 });
    expect(calls).toHaveBeenCalledWith(99);
  });
  it('colour picker: the same colour typed again is no edit; channels work', () => {
    const calls = vi.fn();
    const r = render(() => <ColorPicker value={colorOf('#336699')} label="Fill" onInput={calls} />);
    fireEvent.click(r.getByLabelText('Fill'));
    const hex = document.querySelector<HTMLInputElement>('[aria-label="Hex colour"]');
    const red = document.querySelector<HTMLInputElement>('[aria-label="Red"]');
    if (!hex || !red) throw new Error('no fields');
    fireEvent.input(hex, { target: { value: '#336699' } });
    fireEvent.blur(hex);
    expect(calls).not.toHaveBeenCalled();
    fireEvent.focus(red);
    fireEvent.input(red, { target: { value: '255' } });
    fireEvent.blur(red);
    expect(calls).toHaveBeenCalledOnce();
    expect(calls.mock.calls[0]?.[0]).toMatchObject({ r: 1 });
  });
});

describe('primitives', () => {
  it('row label scrubs, Shift is coarser', () => {
    const seen: number[] = [];
    const r = render(() => (
      <PropertyRow label="Size" scrub={{ value: 10, min: 0, max: 100, step: 1, onInput: (v) => seen.push(v) }}>
        <span />
      </PropertyRow>
    ));
    drag(r.getByText('Size'), 1, 20, 400);
    expect(seen).toEqual([20, 100]);
  });
  it('row menu opens with the right button and from the keyboard', () => {
    const action = vi.fn();
    const r = render(() => (
      <PropertyRow label="Size" menu={() => [{ label: 'Reset it', action }]}>
        <button>b</button>
      </PropertyRow>
    ));
    fireEvent.contextMenu(r.getByText('b'));
    fireEvent.keyDown(window, { key: 'ArrowDown' });
    fireEvent.keyDown(window, { key: 'Enter' });
    expect(action).toHaveBeenCalledOnce();
  });
  it('toggle, checkbox, tabs, select, section, dialog and menu', () => {
    const seen: unknown[] = [];
    const [v, setV] = createSignal('a');
    const push = (x: unknown): void => void seen.push(x);
    const r = render(() => (
      <>
        <Toggle value={false} onChange={push} aria-label="toggle" />
        <Checkbox value onChange={push} label="check" />
        <Tabs
          tabs={[
            { id: 'a', label: 'A' },
            { id: 'b', label: 'B' },
          ]}
          value={v()}
          onChange={setV}
        />
        <Select
          value={1}
          options={[
            { value: 1, label: 'one' },
            { value: 2, label: 'two' },
          ]}
          onChange={push}
          aria-label="sel"
        />
        <Section title="Part">
          <i>inside</i>
        </Section>
        <Dialog title="Box" onClose={() => push('closed')}>
          <span />
        </Dialog>
      </>
    ));
    fireEvent.click(r.getByRole('switch'));
    fireEvent.click(r.getByRole('checkbox'));
    fireEvent.click(r.getByRole('tab', { name: 'B' }));
    expect(r.getByRole('tab', { name: 'B' }).getAttribute('aria-selected')).toBe('true');
    fireEvent.change(r.getByLabelText('sel'), { target: { value: '2' } });
    const head = r.getByText('Part');
    fireEvent.click(head);
    expect(head.getAttribute('aria-expanded')).toBe('false');
    expect(r.queryByText('inside')).toBeNull();
    fireEvent.click(screen.getByLabelText('Close'));
    expect(seen).toEqual([true, false, 2, 'closed']);
    const close = vi.fn();
    render(() => <Menu x={0} y={0} items={[{ label: 'x' }]} onClose={close} />);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(close).toHaveBeenCalledOnce();
  });
});

describe('rows on many clips', () => {
  const many = async (n: number): Promise<void> => {
    for (let i = 0; i < n; i++) await addText(`t${i}`);
    setUi(
      'selection',
      clips().map((c) => c.id),
    );
  };
  it('every row can be used from the keyboard and changes all selected clips', async () => {
    await many(3);
    const c = first();
    const r = render(() => (
      <>
        <AnimRow clip={c} path={`${V}.opacity`} label="Opacity" min={0} max={100} k={100} def={100} />
        <ScaleRow clip={c} path={`${V}.scale`} uniform />
        <Vec2Row clip={c} path={`${V}.position`} label="Position" kx={960} ky={540} />
        <NumRow clip={c} path={`${V}.motionBlur`} label="Blur" min={0} max={1} step={0.1} def={0} />
        <BoolRow clip={c} path={`${V}.flipH`} label="Mirror" />
        <ColorRow clip={c} path="kind.text.style.fill.color" label="Fill" />
        <SelectRow
          clip={c}
          path={`${V}.blendMode`}
          label="Mode"
          options={[
            { value: 'normal', label: 'Normal' },
            { value: 'screen', label: 'Screen' },
          ]}
        />
      </>
    ));
    const type = (label: string, value: string): void => {
      const el = r.getByLabelText(label);
      fireEvent.focus(el);
      fireEvent.input(el, { target: { value } });
      fireEvent.blur(el);
    };
    type('Opacity value', '40');
    type('Scale value', '200');
    type('Position X', '96');
    fireEvent.keyDown(r.getByLabelText('Blur'), { key: 'End' });
    fireEvent.blur(r.getByLabelText('Blur'));
    fireEvent.click(r.getByLabelText('Mirror'));
    fireEvent.change(r.getByLabelText('Mode'), { target: { value: 'screen' } });
    await settled();
    for (const x of clips()) {
      expect(at(x, `${V}.opacity.base`)).toBeCloseTo(0.4);
      expect(at(x, `${V}.scale.base`)).toEqual({ x: 2, y: 2 });
      expect((at(x, `${V}.position.base`) as { x: number }).x).toBeCloseTo(0.1);
      expect(at(x, `${V}.motionBlur`)).toBe(1);
      expect(at(x, `${V}.flipH`)).toBe(true);
      expect(at(x, `${V}.blendMode`)).toBe('screen');
    }
  });
  it('a slider drag over 20 clips is one undo step and each step is fast', async () => {
    await many(20);
    const c = first();
    const rev = project.rev;
    const r = render(() => (
      <AnimRow clip={c} path={`${V}.opacity`} label="Opacity" min={0} max={100} k={100} def={100} />
    ));
    const label = r.getByText('Opacity');
    fireEvent.pointerDown(label, { button: 0, pointerId: 1, clientX: 0 });
    const took: number[] = [];
    for (let i = 1; i <= 60; i++) {
      const t = performance.now();
      fireEvent.pointerMove(label, { pointerId: 1, clientX: -i * 2 });
      took.push(performance.now() - t);
    }
    fireEvent.pointerUp(label, { pointerId: 1, clientX: -120 });
    await settled();
    took.sort((a, b) => a - b);
    expect(took[56]).toBeLessThan(33);
    expect(project.rev).toBe(rev + 1);
    expect(clips().every((x) => Math.abs((at(x, `${V}.opacity.base`) as number) - 0.4) < 1e-6)).toBe(true);
    await undo();
    expect(clips().every((x) => at(x, `${V}.opacity.base`) === 1)).toBe(true);
  });
  it('step row gives its value to the caller', () => {
    const seen: number[] = [];
    const r = render(() => (
      <StepRow label="Amount" value={1} min={0} max={5} def={2} onStep={(v) => (seen.push(v), null)} />
    ));
    fireEvent.click(r.getByLabelText('Reset Amount'));
    expect(seen).toEqual([2]);
  });
});

describe('row menu', () => {
  const item = (c: ClipState, path: string, label: string): { disabled?: boolean; action?: () => void } => {
    const it = rowMenu(c, path).find((x) => x.label === label);
    if (!it) throw new Error(label);
    return it;
  };
  it('copies a value and keyframes to another clip', async () => {
    await addText('a');
    const a = first();
    setUi('selection', [a.id]);
    await setAnimAll(a, `${V}.opacity`, 0.5);
    await toggleKeyframe(a, `${V}.rotation`);
    await addText('b');
    const b = clips().find((c) => c.id !== a.id);
    if (!b) throw new Error('no b');
    item(a, `${V}.opacity`, 'Copy value').action?.();
    item(a, `${V}.rotation`, 'Copy keyframes').action?.();
    setUi('selection', [b.id]);
    // A number does not fit a position.
    expect(item(b, `${V}.position`, 'Paste value').disabled).toBe(true);
    expect(item(b, `${V}.position`, 'Paste keyframes').disabled).toBe(true);
    item(b, `${V}.opacity`, 'Paste value').action?.();
    item(b, `${V}.rotation`, 'Paste keyframes').action?.();
    await settled();
    expect(at(b, `${V}.opacity.base`)).toBe(0.5);
    const [ka, kb] = [a, b].map((c) => at(c, `${V}.rotation.keyframes`) as { id: string; t: number }[]);
    expect(kb).toHaveLength(1);
    expect(kb?.[0]?.id).not.toBe(ka?.[0]?.id);
    item(b, `${V}.rotation`, 'Clear keyframes').action?.();
    await settled();
    expect(at(b, `${V}.rotation.keyframes`) ?? []).toEqual([]);
  });
});

describe('attributes', () => {
  it('removes only the chosen ones, as one step', async () => {
    await addText('a');
    const c = first();
    setUi('selection', [c.id]);
    await setAnimAll(c, `${V}.opacity`, 0.5);
    await setAnimAll(c, `${V}.rotation`, 30);
    const rev = project.rev;
    await removeAttributes({ ...attrMask(false), transform: true });
    expect(at(c, `${V}.rotation.base`)).toBe(0);
    expect(at(c, `${V}.opacity.base`)).toBe(0.5);
    expect(project.rev).toBe(rev + 1);
  });
  it('the dialog offers what the clip has', async () => {
    await addText('a');
    setUi('selection', [first().id]);
    copyAttributes();
    expect(ui.clipboard?.kind).toBe('attributes');
    render(() => <AttributesDialog />);
    openRemoveAttributes();
    expect(screen.queryByText('Text style')).not.toBeNull();
    expect(screen.queryByText('Speed')).toBeNull();
    fireEvent.click(screen.getByLabelText('Close'));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('panel values', () => {
  it('move at most 15 times a second while playing, and exactly on a seek', async () => {
    onClockSync({ time: 0, at: performance.now(), rate: 1, playing: true });
    const seen = new Set<number>();
    const heads = new Set<number>();
    const t0 = performance.now();
    while (performance.now() - t0 < 300) {
      seen.add(panelTime());
      heads.add(playhead());
      await new Promise((r) => setTimeout(r, 4));
    }
    expect(seen.size).toBeLessThanOrEqual(6);
    expect(heads.size).toBeGreaterThan(seen.size);
    onClockSync({ time: 0, at: performance.now(), rate: 1, playing: false });
    setPlayhead(2 * S);
    expect(panelTime()).toBe(2 * S);
  });
  it('lists the colours in use, most used first', () => {
    const red = colorOf('#ff0000');
    expect(colorsIn([{ kind: { a: red, b: [{ c: red }] } }, { kind: { a: colorOf('#00ff00') } }])).toEqual([
      '#ff0000',
      '#00ff00',
    ]);
  });
});
