// Dragging from the panels: the item itself appears where it would land,
// before the release; Esc and leaving give everything back.
const R = {};
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const st = () => h.state();
const count = () => Object.keys(st().clips).length;
const shown = () => Object.keys(st().shown).length;
const tl = h.$('.tl-body').getBoundingClientRect();
const stage = h.$('.stage').getBoundingClientRect();
const carry = async (item, x, y, end = 'drop', o = {}) => {
  const b = item.getBoundingClientRect();
  const x0 = b.left + b.width / 2,
    y0 = b.top + b.height / 3;
  h.ptr(item, 'pointerdown', x0, y0, o);
  for (let i = 1; i <= 8; i++) {
    h.ptr(item, 'pointermove', x0 + ((x - x0) * i) / 8, y0 + ((y - y0) * i) / 8, o);
    await h.sleep(18);
  }
  await h.sleep(80);
  const seen = {
    shown: shown(),
    count: count(),
    ghost: !!h.$('.drag-ghost'),
    box: h.$('.bbox')?.getBoundingClientRect(),
  };
  if (end === 'esc') h.key('Escape', { target: document.body });
  h.ptr(item, 'pointerup', x, y, o);
  await h.sleep(300);
  return seen;
};
const tab = async (name) => {
  h.$$('.atab')
    .find((b) => b.textContent.trim() === name)
    ?.click();
  await h.sleep(250);
};
const cx = stage.left + stage.width * 0.3,
  cy = stage.top + stage.height * 0.3;
await tab('Stickers');
const card = await h.until(() => h.$('.acard .sticker')?.closest('.acard'));
let n = count();
let s = await carry(card, cx, cy, 'esc');
R.liveOnCanvas = s.shown === n + 1 && s.count === n;
R.escNothing = count() === n && shown() === n && !h.$('.drag-ghost');
s = await carry(card, cx, cy);
R.dropped = count() === n + 1;
const a = s.box,
  b = h.$('.bbox')?.getBoundingClientRect();
R.sameBox = !!a && !!b && ['left', 'top', 'width', 'height'].every((k) => Math.abs(a[k] - b[k]) <= 1);
R.atPointer = !!b && Math.abs(b.left + b.width / 2 - cx) < 10 && Math.abs(b.top + b.height / 2 - cy) < 10;
R.selected = st().clips[st().selection[0]]?.kind.type === 'sticker';
n = count();
s = await carry(card, tl.left + 148 + 60 * 7, tl.top + 60);
const id = st().selection[0];
R.onTimeline = count() === n + 1 && Math.abs(st().clips[id].start / 705600000 - 7) < 0.2;
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(200);
R.oneUndo = count() === n;
R.ok = Object.values(R).every(Boolean);
return R;
