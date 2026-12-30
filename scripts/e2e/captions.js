// The captions panel: import, typing, Enter to split and to go on, joining,
// timing tools and undo.
const R = {};
const btn = (t) => h.$$('.captab button').find((b) => b.textContent.trim() === t);
await h.until(() => h.$('.tl-body'));
const caps = () =>
  Object.values(h.state().clips)
    .filter((c) => c.kind.type === 'caption')
    .sort((a, b) => a.start - b.start);
const texts = () => caps().map((c) => c.kind.text);
const S = 705600000;
h.key('t', { ctrlKey: true, shiftKey: true, target: document.body });
const area = () => document.activeElement?.closest('.caprow') && document.activeElement;
let el = await h.until(area);
R.added = caps().length === 1;
h.typeText(el, 'First caption here');
await h.sleep(150);
el.setSelectionRange(14, 14);
h.key('Enter', { target: el });
await h.until(() => caps().length === 2);
R.split =
  JSON.stringify(texts()) === '["First caption","here"]' && caps()[0].start + caps()[0].duration === caps()[1].start;
el = await h.until(() => area()?.value === 'here' && area());
el.setSelectionRange(0, 0);
h.key('Backspace', { target: el });
await h.until(() => caps().length === 1);
R.joined = texts()[0] === 'First caption here' && caps()[0].duration === 2 * S;
el = await h.until(() => area()?.value === 'First caption here' && area());
el.setSelectionRange(18, 18);
h.key('Enter', { target: el });
await h.until(() => caps().length === 2);
el = await h.until(() => area()?.value === '' && area());
h.typeText(el, 'Second');
await h.sleep(100);
el.blur();
await h.sleep(1200); // an offscreen window sends no blur event
R.goesOn = texts()[1] === 'Second' && caps()[1].start === 2 * S;
await h.sleep(100);
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(200);
R.undoText = texts()[1] === '';
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(200);
R.undoAdd = caps().length === 1;
// A big file: one undo step, few rows in the page.
const stamp = (t) => new Date(t * 1000).toISOString().slice(11, 23).replace('.', ',');
const srt = Array.from(
  { length: 2000 },
  (_, i) => `${i + 1}\n${stamp(10 + i * 2)} --> ${stamp(12 + i * 2)}\n<b>Line</b> ${i}\n`,
).join('\n');
const click = HTMLInputElement.prototype.click;
HTMLInputElement.prototype.click = function () {
  const d = new DataTransfer();
  d.items.add(new File([srt], 'x.srt'));
  Object.defineProperty(this, 'files', { value: d.files });
  this.onchange();
};
const t0 = performance.now();
btn('Import file').click();
await h.until(() => caps().length === 2001, 20000);
R.importMs = Math.round(performance.now() - t0);
HTMLInputElement.prototype.click = click;
await h.sleep(200);
R.importFast = R.importMs < 4000;
R.bold = caps()[5].kind.spans[0]?.style.bold === true && texts()[5] === 'Line 4';
const n = h.$$('.caprow').length;
R.virtual = n > 3 && n < 60;
h.$('.caplist').scrollTop = 60000;
await h.sleep(100);
R.scrolls = !!h.$$('.caprow textarea').find((x) => /Line 9\d\d/.test(x.value));
btn('Timing').click();
await h.sleep(50);
btn('Fix gaps').click();
await h.sleep(600);
R.gaps = caps()[7].start - caps()[6].start - caps()[6].duration > 0;
const ok = Object.entries(R).every(([k, v]) => v === true || k === 'importMs');
return { ...R, toasts: h.toasts(), ok };
