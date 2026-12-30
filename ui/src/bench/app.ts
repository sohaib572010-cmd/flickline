// In-app latency bench: only bundled with VITE_BENCH=1 (scripts/bench-app.sh)
// and only driven by a shell built with `--features bench`. It works the real
// application through real DOM events and measures input → frame on screen.
import { invoke } from '@tauri-apps/api/core';
import { openProject } from '../app/App';
import * as A from '../core/actions';
import { closeText, openText } from '../core/textSession';
import { onDraw, type DrawInfo } from '../core/latency';
import { liveSeq } from '../core/live';
import { project, type ClipState } from '../core/store/project';
import { select, setUi, ui } from '../core/store/ui';
import { setPlayhead } from '../core/store/playback';

const LIMIT_MS = 70_000;

interface Summary {
  n: number;
  p50: number;
  p95: number;
  max: number;
  /** Time the backend took for the same frames. */
  render?: Summary;
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const raf = (): Promise<number> => new Promise((r) => requestAnimationFrame(r));
const $ = (s: string): Element | null => document.querySelector(s);

const summary = (samples: number[]): Summary => {
  const s = [...samples].sort((a, b) => a - b);
  const q = (p: number): number => Math.round((s[Math.min(s.length - 1, Math.floor(p * s.length))] ?? 0) * 10) / 10;
  return { n: s.length, p50: q(0.5), p95: q(0.95), max: q(1) };
};

let last: DrawInfo | null = null;
let lostFrames = 0;
/** Resolves with the draw time of the first frame newer than `after`. */
const nextDraw = (after: number, step: number, ms = 1000): Promise<number | null> =>
  new Promise((resolve) => {
    const t = setTimeout(() => {
      un();
      lostFrames++;
      resolve(null);
    }, ms);
    const un = onDraw((d) => {
      // A gesture step is on screen when a frame says so; a plain edit with any newer frame.
      if (d.seq <= after || (step > 0 && d.live < step)) return;
      clearTimeout(t);
      un();
      resolve(d.at);
    });
  });

/** Waits until no frame has been drawn for a while (settle frames done). */
const quiet = async (ms = 260): Promise<void> => {
  let seq = last?.seq ?? 0;
  for (;;) {
    await sleep(ms);
    if ((last?.seq ?? 0) === seq) return;
    seq = last?.seq ?? 0;
  }
};

/** Runs `step(i)` n times, one at a time, timing step → next drawn frame. */
async function measure(n: number, step: (i: number) => void, settled = 12): Promise<Summary> {
  const samples: number[] = [];
  const render: number[] = [];
  for (let i = 0; i < n; i++) {
    const seq = last?.seq ?? 0;
    const t0 = performance.now();
    const before = liveSeq();
    step(i);
    const t1 = await nextDraw(seq, liveSeq() > before ? liveSeq() : 0);
    if (t1 !== null) {
      samples.push(t1 - t0);
      render.push(last?.renderMs ?? 0);
    }
    // Vary the phase against the display refresh.
    await sleep(settled + (i % 7) * 2);
  }
  return { ...summary(samples), render: summary(render) };
}

/** Largest gap between animation frames while `f` runs. */
async function gaps<T>(f: () => Promise<T>): Promise<{ value: T; over50: number; maxGap: number }> {
  let on = true;
  let prev = performance.now();
  let maxGap = 0;
  let over50 = 0;
  const tick = (t: number): void => {
    maxGap = Math.max(maxGap, t - prev);
    if (t - prev > 66) over50++;
    prev = t;
    if (on) requestAnimationFrame(tick);
  };
  await raf();
  prev = performance.now();
  requestAnimationFrame(tick);
  const value = await f();
  on = false;
  return { value, over50, maxGap: Math.round(maxGap * 10) / 10 };
}

const pointer = (el: Element, type: string, x: number, y: number, o: PointerEventInit = {}): void => {
  el.dispatchEvent(
    new PointerEvent(type, {
      clientX: x,
      clientY: y,
      bubbles: true,
      cancelable: true,
      pointerId: 1,
      isPrimary: true,
      button: type === 'pointermove' ? -1 : 0,
      buttons: type === 'pointerup' ? 0 : 1,
      ...o,
    }),
  );
};
/** Synthetic pointers cannot be captured; make the calls harmless. */
function allowFakeCapture(): void {
  Element.prototype.setPointerCapture = () => undefined;
  Element.prototype.releasePointerCapture = () => undefined;
}

const center = (el: Element): [number, number] => {
  const r = el.getBoundingClientRect();
  return [r.left + r.width / 2, r.top + r.height / 2];
};

async function drag(
  sel: () => Element | null,
  n: number,
  dx: (i: number) => [number, number],
  /** Where to press: the middle of this element. */
  at: () => Element | null = sel,
): Promise<Summary> {
  const el = sel();
  const spot = at();
  if (!el || !spot) throw new Error('drag target missing');
  const [x, y] = center(spot);
  pointer(el, 'pointerdown', x, y);
  pointer(el, 'pointermove', x + 6, y);
  await quiet();
  const r = await measure(n, (i) => {
    const [ox, oy] = dx(i);
    pointer(sel() ?? el, 'pointermove', x + ox, y + oy);
  });
  pointer(sel() ?? el, 'pointerup', x + 10, y);
  await A.settled();
  await quiet();
  return r;
}

const wave = (i: number, a: number): number => Math.round(Math.sin(i / 6) * a + (i % 2));

function typeInto(el: HTMLTextAreaElement, ch: string): void {
  el.setSelectionRange(el.value.length, el.value.length);
  const ev = { bubbles: true, cancelable: true, inputType: 'insertText', data: ch };
  if (!el.dispatchEvent(new InputEvent('beforeinput', ev))) return;
  el.value += ch;
  el.dispatchEvent(new InputEvent('input', ev));
}

const styled = {
  fontSize: 160,
  stroke: { enabled: true, width: 8 },
  shadow: { enabled: true, blur: 12, distance: 10 },
  glow: { enabled: true, radius: 20 },
  background: { enabled: true },
};

async function typing(clip: ClipState, n: number): Promise<Summary> {
  select([clip.id]);
  await sleep(150);
  openText(clip.id, { canvas: true });
  await sleep(150);
  const field = (): HTMLTextAreaElement | null => document.querySelector<HTMLTextAreaElement>('.text-input');
  const el = field();
  if (!el) throw new Error('no text field');
  el.focus();
  await quiet();
  const text = 'the quick brown fox jumps over the lazy dog ';
  const r = await measure(n, (i) => {
    const f = field() ?? el;
    if (i % 24 === 23) {
      f.value = 'Hello';
      f.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: null }));
    } else typeInto(f, text[i % text.length] ?? 'a');
  });
  closeText();
  await A.settled();
  await quiet();
  return r;
}

/** What the bench is doing, for the report when it does not finish. */
let stage = 'start';
const out: Record<string, unknown> = {};

async function runAll(id: string): Promise<Record<string, unknown>> {
  stage = 'open';
  allowFakeCapture();
  onDraw((d) => (last = d));
  const t0 = performance.now();
  await openProject(id);
  const openMs = Math.round(performance.now() - t0);
  stage = 'first frame';
  while (!last) await sleep(20);
  stage = 'settle';
  await quiet(600);
  const findText = (): ClipState | undefined => Object.values(project.clips).find((c) => c.kind.type === 'text');
  if (!findText()) {
    await A.addText('Hello');
    await quiet();
  }
  const clips = Object.values(project.clips);
  const text = findText();
  if (!text) throw new Error('bench project needs a text clip');
  const at = Math.round(text.start + text.duration / 2);
  setPlayhead(at);
  A.seek(at);
  await quiet();
  const N = 90;
  Object.assign(out, { clips: clips.length, openMs });

  const applied: number[] = [];
  stage = 'commandToDraw';
  out.commandToDraw = await measure(N, (i) => {
    const t = performance.now();
    void A.run({
      type: 'setClipProps',
      id: text.id,
      patch: { kind: { visual: { position: { base: { x: 0.1 + wave(i, 40) / 1000, y: 0.1 } } } } },
    }).then(() => applied.push(performance.now() - t));
  });
  out.runApplied = summary(applied);

  stage = 'typing';
  out.typing = await typing(text, N);
  await A.run({ type: 'setClipProps', id: text.id, patch: { kind: { style: styled } } });
  stage = 'typingStyled';
  out.typingStyled = await typing(text, N);

  select([text.id]);
  await sleep(150);
  const jank = await gaps(async () => {
    stage = 'gizmo';
    out.gizmo = await drag(
      () => $('.stage'),
      N,
      (i) => [wave(i, 60), wave(i, 30)],
      () => $('.bbox'),
    );
    stage = 'slider';
    out.slider = await drag(
      () => $('.inspector .slider[aria-label="Scale"], .inspector .slider'),
      N,
      (i) => [wave(i, 30), 0],
    );
    stage = 'scrub';
    out.scrub = await drag(
      () => $('.pscrub'),
      N,
      (i) => [wave(i, 40), 0],
    );
  });
  out.longFrames = jank.over50;
  out.maxFrameGap = jank.maxGap;
  const tl = (window as unknown as { __flicklineBench?: { timeline?: (n: number) => Promise<Summary> } })
    .__flicklineBench?.timeline;
  if (tl) out.timelinePaint = await tl(300);
  out.lostFrames = lostFrames;
  out.panel = { width: last.width, dpr: window.devicePixelRatio, px: ui.pxPerSec };
  return out;
}

export async function startBench(): Promise<void> {
  let report: Record<string, unknown>;
  try {
    const id = await invoke<string>('bench_project');
    setUi('quality', 'full');
    report = await Promise.race([
      runAll(id),
      sleep(LIMIT_MS).then((): Record<string, unknown> => {
        const at = `last frame ${JSON.stringify(last)}, live ${liveSeq()}, lost ${lostFrames}`;
        return { error: `no result after ${LIMIT_MS} ms, stage "${stage}": ${at}`, ...out };
      }),
    ]);
  } catch (e) {
    report = { error: `${String(e)} ${(e as Error).stack ?? ''}` };
  }
  await invoke('bench_report', { report });
}
