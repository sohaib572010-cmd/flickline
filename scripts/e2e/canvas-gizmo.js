// Direct manipulation on the canvas: select and move in one press, corner,
// side and rotate handles, Alt copy, marquee, nudging, Esc and undo.
const R = {};
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const stage = h.$('.stage');
const clips = () => h.state().clips;
const drag = async (el, x0, y0, x1, y1, o = {}) => {
  h.ptr(el, 'pointerdown', x0, y0, o);
  for (let i = 1; i <= 8; i++) {
    h.ptr(el, 'pointermove', x0 + ((x1 - x0) * i) / 8, y0 + ((y1 - y0) * i) / 8, o);
    await h.sleep(16);
  }
  h.ptr(el, 'pointerup', x1, y1, o);
  await h.sleep(250);
};
const mid = (el) => {
  const b = el.getBoundingClientRect();
  return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
};
const press = (x, y) => {
  h.ptr(stage, 'pointerdown', x, y);
  h.ptr(stage, 'pointerup', x, y);
};
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
h.key('t', { ctrlKey: true, target: document.body });
const f = await h.until(() => h.$('.text-input'));
await h.sleep(200);
h.key('Escape', { target: f });
await h.sleep(300);
const id = h.state().selection[0];
const vis = () => structuredClone(clips()[id].kind.visual);
const v00 = vis();
const s = stage.getBoundingClientRect();
press(s.left + 3, s.top + 3);
await h.sleep(60);
R.deselect = h.state().selection.length === 0;
// One press selects and drags.
let c = { x: s.left + s.width / 2, y: s.top + s.height / 2 };
await drag(stage, c.x, c.y, c.x + 90, c.y - 60);
R.pressMoves = h.state().selection[0] === id && !same(vis().position, v00.position);
// Corner: larger, the centre stays.
let v = vis();
let el = h.$$('[data-handle="corner"]')[2];
c = mid(el);
await drag(el, c.x, c.y, c.x + 50, c.y + 30);
R.cornerScales = !same(vis().scale, v.scale) && same(vis().position, v.position);
// Side handle: wraps the text, does not stretch it.
v = vis();
el = h.$('[data-handle="x"]');
c = mid(el);
await drag(el, c.x, c.y, c.x + 40, c.y);
R.sideWraps = same(vis().scale, v.scale) && clips()[id].kind.style.wrapWidth !== 0.9;
el = h.$('[data-handle="rotate"]');
c = mid(el);
await drag(el, c.x, c.y, c.x - 60, c.y - 10);
R.rotates = !same(vis().rotation, v.rotation);
// Esc gives everything back.
v = vis();
c = mid(h.$('.bbox'));
h.ptr(stage, 'pointerdown', c.x, c.y);
for (let i = 1; i < 5; i++) {
  h.ptr(stage, 'pointermove', c.x + i * 15, c.y);
  await h.sleep(16);
}
h.esc(stage);
await h.sleep(60);
h.ptr(stage, 'pointerup', c.x + 60, c.y);
await h.sleep(250);
R.escRestores = same(vis(), v);
// Arrow keys: one step in history for the burst.
const player = h.$('.player');
player.focus();
for (let i = 0; i < 5; i++) h.key('ArrowRight', { target: player });
await h.sleep(900);
R.nudged = !same(vis().position, v.position);
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(300);
R.nudgeOneUndo = same(vis(), v);
// Alt+drag leaves the original and moves a copy.
const n = Object.keys(clips()).length;
c = mid(h.$('.bbox'));
await drag(stage, c.x, c.y, c.x - 80, c.y + 40, { altKey: true });
R.altCopies = Object.keys(clips()).length === n + 1 && h.state().selection[0] !== id && same(vis(), v);
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(300);
R.copyOneUndo = Object.keys(clips()).length === n;
// Selection frame from outside the picture.
press(s.left + 3, s.top + 3);
await h.sleep(500);
await drag(stage, s.left + 3, s.top + 3, s.right - 4, s.bottom - 4);
R.marquee = h.state().selection.includes(id);
h.ctxmenu(stage, c.x, c.y);
await h.sleep(80);
R.menu = h.$$('.menu button.item').some((b) => b.textContent.includes('Edit text'));
const ok = Object.values(R).every((x) => x === true);
return { ...R, vis: ok ? null : vis(), toasts: h.toasts(), ok };
