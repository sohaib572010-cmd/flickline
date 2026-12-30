// Multicam: create from the clip menu (timeline sync), cut with number keys, angle viewer.
const R = {};
const body = await h.until(() => h.$('.tl-body'));
const st = () => h.B().state();
const segs = () =>
  Object.values(st().clips)
    .filter((c) => c.kind?.multicam)
    .sort((a, b) => a.start - b.start);
const realClick = (el) => {
  const b = el.getBoundingClientRect();
  const cx = b.left + b.width / 2,
    cy = b.top + b.height / 2;
  el.dispatchEvent(new MouseEvent('mouseenter', { clientX: cx, clientY: cy }));
  el.dispatchEvent(new MouseEvent('mousedown', { clientX: cx, clientY: cy, bubbles: true }));
  el.dispatchEvent(new MouseEvent('mouseup', { clientX: cx, clientY: cy, bubbles: true }));
  el.dispatchEvent(new MouseEvent('click', { clientX: cx, clientY: cy, bubbles: true }));
};
const menuItem = (label) => h.$$('.menu button.item').find((b) => b.textContent.trim().startsWith(label));
// Select both video clips (click + shift-click).
h.ptr(body, 'pointerdown', 300, 760);
h.ptr(body, 'pointerup', 300, 760);
await h.sleep(80);
h.ptr(body, 'pointerdown', 600, 760, { shiftKey: true });
h.ptr(body, 'pointerup', 600, 760, { shiftKey: true });
await h.sleep(120);
R.selected = st().selection?.length ?? null;
h.ctxmenu(body, 300, 760);
await h.sleep(80);
const top = menuItem('Create multicam clip');
R.menuShown = !!top;
top?.dispatchEvent(new MouseEvent('mouseenter'));
await h.sleep(80);
const sub = menuItem('Sync by first frame');
if (sub) realClick(sub);
await h.sleep(400);
R.groups = st().multicam?.length;
R.segmentsAfterCreate = segs().length;
// Seek to 3 s (ruler), press "2": cut to angle 2 at the playhead.
h.ptr(body, 'pointerdown', 155 + 3 * 60, 565);
h.ptr(body, 'pointerup', 155 + 3 * 60, 565);
await h.sleep(200);
h.key('2', { target: document.body });
await h.sleep(400);
const s2 = segs();
R.segmentsAfterCut = s2.length;
R.rightAngle = s2[1]?.kind.multicam.angle;
R.rightSourceIn = s2[1] ? s2[1].kind.sourceIn / 705600000 : null;
R.cutAt = s2[1] ? s2[1].start / 705600000 : null;
// Angle viewer.
const btn = h.$$('.angles-btn')[0];
R.anglesButton = !!btn;
if (btn) h.click(btn);
await h.sleep(300);
R.cells = h.$$('.angle-cell').length;
R.activeCell = h.$$('.angle-cell').findIndex((c) => c.classList.contains('active'));
// Click angle 1: switches the segment under the playhead back (no new cut).
const shotDone = true;
const c0 = h.$$('.angle-cell')[0];
if (c0) h.click(c0);
await h.sleep(400);
R.afterCellAngles = segs().map((c) => c.kind.multicam.angle);
R.audioClips = Object.values(st().clips)
  .filter((c) => c.kind?.audioOnly)
  .map((c) => [c.start / 705600000, c.duration / 705600000]);
R.toasts = h.toasts();
R.ok =
  R.audioClips.length === 1 &&
  R.cutAt > 2.9 &&
  R.cutAt < 3.1 &&
  Math.abs(R.rightSourceIn - R.cutAt) < 0.001 &&
  R.menuShown &&
  R.groups === 1 &&
  R.segmentsAfterCreate === 1 &&
  R.segmentsAfterCut === 2 &&
  R.rightAngle === 1 &&
  R.cells === 2 &&
  R.activeCell === 1 &&
  JSON.stringify(R.afterCellAngles) === '[0,0]';
return R;
