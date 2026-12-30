// Every way of editing on the timeline: what is shown while dragging is what
// is stored on release, Esc gives everything back, one undo step each.
const R = {};
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const S = 705600000;
const el = h.$('.tl-body');
const st = () => h.state();
const main = () => st().tracks.find((t) => t.isMain);
const onMain = () =>
  Object.values(st().clips)
    .filter((c) => c.trackId === main().id)
    .sort((a, b) => a.start - b.start);
const box = el.getBoundingClientRect();
const X = (sec) => box.left + 148 + sec * st().px[0] - st().px[1];
// A track made by the gesture gets its identity on release.
const known = new Set(st().tracks.map((t) => t.id));
const flat = () => {
  const o = {};
  for (const [id, [track, ...v]] of Object.entries(st().shown))
    o[id] = JSON.stringify([known.has(track) ? track : 'new', ...v]);
  return o;
};
const same = (a, b) => {
  const k = Object.keys(a).sort();
  return JSON.stringify(k) === JSON.stringify(Object.keys(b).sort()) && k.every((i) => a[i] === b[i]);
};
// Row of the main track: probe by selecting.
let mainY = 0,
  textY = 0;
for (let y = box.top + 40; y < box.bottom - 10; y += 8) {
  h.ptr(el, 'pointerdown', X(3), y);
  h.ptr(el, 'pointerup', X(3), y);
  await h.sleep(20);
  const c = st().clips[st().selection[0]];
  if (c?.kind.type === 'media' && c.trackId === main().id && !mainY) mainY = y + 14;
  if (c?.kind.type === 'text' && !textY) textY = y + 8;
}
R.rows = mainY > 0 && textY > 0;
const tool = async (k) => {
  h.key('Escape', { target: document.body });
  h.key(k, { target: document.body });
  await h.sleep(60);
};
const drag = async (x0, y0, x1, y1, o, end) => {
  h.ptr(el, 'pointermove', x0, y0, { buttons: 0 });
  h.ptr(el, 'pointerdown', x0, y0, o);
  for (let i = 1; i <= 8; i++) {
    h.ptr(el, 'pointermove', x0 + ((x1 - x0) * i) / 8, y0 + ((y1 - y0) * i) / 8, o);
    await h.sleep(18);
  }
  await h.sleep(60);
  const shown = flat();
  if (end === 'esc') h.key('Escape', { target: document.body });
  h.ptr(el, 'pointerup', x1, y1, o);
  await h.sleep(260);
  return shown;
};
const detail = {};
/** Same drag twice: abandoned, then done, then undone. */
const check = async (name, x0, y0, x1, y1, o = {}, sameIds = true) => {
  const before = flat();
  const s1 = await drag(x0, y0, x1, y1, o, 'esc');
  const esc = same(flat(), before);
  const s2 = await drag(x0, y0, x1, y1, o);
  const after = flat();
  const changed = !same(before, after);
  const values = (f) => Object.values(f).sort().join();
  const exact = sameIds ? same(s2, after) : values(s2) === values(after);
  h.key('z', { ctrlKey: true, target: document.body });
  await h.sleep(260);
  const undone = same(flat(), before);
  const moved = !same(before, s1);
  R[name] = esc && changed && exact && undone && moved;
  if (!R[name]) detail[name] = { esc, changed, exact, undone, moved, before, s2, after };
};
await tool('v');
await check('moveText', X(2), textY, X(4.3), textY);
await check('moveToNewTrack', X(2), textY, X(2.5), box.top + 34);
await check('reorderMain', X(8), mainY, X(1), mainY);
await check('trimEnd', X(10) - 3, mainY, X(8.5), mainY);
await check('trimStart', X(6) + 3, mainY, X(7), mainY);
await check('trimTextEnd', X(4) - 3, textY, X(5), textY);
await check('duplicate', X(2), textY, X(6.5), textY, { altKey: true }, false);
await tool('r');
await check('ripple', X(6) - 3, mainY, X(5), mainY);
// Material outside the clips is needed for roll, slip and slide: trim first.
await tool('v');
await drag(X(6) - 3, mainY, X(4), mainY);
await drag(X(4) + 3, mainY, X(5), mainY);
const n = onMain().length;
await tool('t');
const cut = () => onMain()[1].start / S;
await check('roll', X(cut()) - 2, mainY, X(cut() - 0.7), mainY);
await tool('y');
await check('slip', X(2), mainY, X(1.2), mainY);
await tool('v');
h.ptr(el, 'pointerdown', X(1), mainY);
h.ptr(el, 'pointerup', X(1), mainY);
await h.sleep(200);
// A third clip, so that the middle one has two neighbours to slide between.
h.key('b', { ctrlKey: true, target: document.body });
await h.sleep(250);
R.split = onMain().length === n + 1;
await tool('u');
await check(
  'slide',
  X((onMain()[1].start + onMain()[1].duration / 2) / S),
  mainY,
  X((onMain()[1].start + onMain()[1].duration / 2) / S + 0.4),
  mainY,
);
await tool('v');
// Marquee.
await drag(X(9.6), box.bottom - 24, X(0.2), box.top + 40);
R.marquee = st().selection.length >= 3;
// The ruler scrubs.
await drag(X(1), box.top + 8, X(3), box.top + 8);
R.ruler = Math.abs(st().playhead / S - 3) < 0.1;
R.ok = Object.values(R).every(Boolean);
return {
  ...R,
  detail: Object.keys(detail).length ? detail : undefined,
  mainY,
  textY,
  px: st().px,
};
