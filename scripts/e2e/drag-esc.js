// Esc during a timeline drag abandons it: nothing moves, nothing lands in undo.
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const body = h.$('.tl-body');
const r = body.getBoundingClientRect();
const before = JSON.stringify(h.state().clips);
const main = h.$$('.tl-head').find((x) => x.querySelector('.cover'));
const mr = main.getBoundingClientRect();
const y = mr.top + mr.height / 2;
const x = r.left + 260;
h.ptr(body, 'pointerdown', x, y);
for (let i = 1; i <= 6; i++) {
  h.ptr(body, 'pointermove', x + i * 30, y - i * 12);
  await h.sleep(16);
}
h.esc(body);
await h.sleep(60);
h.ptr(body, 'pointerup', x + 180, y - 72);
await h.sleep(250);
const after = JSON.stringify(h.state().clips);
return { ok: before === after && !h.state().txnOpen, moved: before !== after };
