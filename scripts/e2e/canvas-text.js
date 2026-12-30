// Writing on the canvas: fast typing, a second language, input methods, line
// breaks, undo, and ways out. Nothing may be lost, reordered or duplicated.
const R = {};
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const stage = h.$('.stage');
const clips = () => h.state().clips;
const before = new Set(Object.keys(clips()));
h.key('t', { ctrlKey: true, target: document.body });
const f = await h.until(() => h.$('.text-input'));
await h.sleep(250);
const id = Object.keys(clips()).find((x) => !before.has(x));
const content = () => clips()[id]?.kind.content;
h.key('Shift', { target: f }); // any key: the editor's own selection counts
R.focused = document.activeElement === f;
R.allSelected = f.selectionStart === 0 && f.selectionEnd === f.value.length && f.value.length > 0;
// 300 characters, some of them in bursts without a pause.
const line = 'The quick brown fox jumps over 12 lazy dogs. ';
const long = line.repeat(7).slice(0, 300);
let back = 0,
  last = 0;
for (let i = 0; i < long.length; i++) {
  h.typeText(f, long[i]);
  if (f.selectionStart < last) back++;
  last = f.selectionStart;
  if (i % 3 === 0) await h.sleep(4);
}
R.caretNeverBack = back === 0 && last === 300;
await h.sleep(500);
R.shownAtOnce = f.value === long;
// Arabic, a line break, then a composition.
h.key('End', { target: f, ctrlKey: true });
h.typeText(f, '\nمرحبا بكم في العالم\n');
await h.compose(f, ['に', 'にほ', 'にほn'], '日本');
const want = long + '\nمرحبا بكم في العالم\n日本';
h.key('Enter', { target: f, keyCode: 229 });
R.imeKeepsOpen = !!h.$('.text-input');
await h.sleep(1300);
R.committed = content() === want;
R.caretDrawn = !!h.$('.text-caret')?.getAttribute('d');
// Selecting shows boxes; Ctrl+B styles only the selection.
h.key('Home', { target: f, ctrlKey: true });
for (let i = 0; i < 9; i++) h.key('ArrowRight', { target: f, shiftKey: true });
await h.sleep(60);
R.selection = h.$$('.text-selection').length > 0;
h.key('b', { ctrlKey: true, target: f });
await h.sleep(250);
const spans = clips()[id].kind.spans;
R.boldPart = spans.length === 1 && spans[0].start === 0 && spans[0].end === 9;
h.key('z', { ctrlKey: true, target: f });
await h.sleep(300);
R.undoStyle = clips()[id].kind.spans.length === 0 && content() === want && !!h.$('.text-input');
h.key('Escape', { target: f });
await h.sleep(300);
R.closedKeepsText = !h.$('.text-input') && content() === want;
// Double-click opens it again, clicking outside closes it.
const box = h.$('.bbox').getBoundingClientRect();
const x = box.left + box.width / 2,
  y = box.top + box.height / 2;
for (let i = 0; i < 2; i++) {
  h.ptr(stage, 'pointerdown', x, y);
  h.ptr(stage, 'pointerup', x, y);
  await h.sleep(40);
}
R.doubleClick = !!(await h.until(() => h.$('.text-input')).catch(() => null));
const s = stage.getBoundingClientRect();
h.ptr(stage, 'pointerdown', s.left + 3, s.top + 3);
h.ptr(stage, 'pointerup', s.left + 3, s.top + 3);
await h.sleep(100);
R.clickOutside = !h.$('.text-input');
// A new text left empty disappears again.
const n = Object.keys(clips()).length;
h.key('t', { ctrlKey: true, target: document.body });
const g = await h.until(() => h.$('.text-input'));
await h.sleep(100);
g.value = '';
g.dispatchEvent(
  new InputEvent('input', {
    bubbles: true,
    inputType: 'deleteContentBackward',
  }),
);
h.key('Escape', { target: g });
await h.sleep(400);
R.emptyRemoved = Object.keys(clips()).length === n;
if (!R.committed) R.got = content();
const ok = Object.values(R).every((v) => v === true);
return { ...R, toasts: h.toasts(), ok };
