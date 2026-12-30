// Command palette and named workspaces.
const R = {};
await h.until(() => h.$('.tl-body'));
const B = h.B();
const clips = () => Object.values(B.state().clips);
const pal = () => h.$('.palette');
const type = async (text) => {
  const el = h.$('.palette input');
  el.value = text;
  el.dispatchEvent(new InputEvent('input', { bubbles: true }));
  await h.sleep(60);
};
const enter = async () => {
  h.key('Enter', { target: h.$('.palette input') });
  await h.sleep(350);
};
const show = async () => {
  h.key('k', { ctrlKey: true, code: 'KeyK' });
  await h.until(() => pal());
};
// 1. Opens by key with the cursor in the field.
await show();
R.focus = document.activeElement === h.$('.palette input');
// 2. Finds and runs a command.
const n = clips().length;
B.setUi({ selection: [] });
await type('add text');
R.found = h.$$('.palette-row').length > 0;
await enter();
R.ran = !pal() && clips().length === n + 1;
h.esc();
await h.sleep(150);
// 3. Finds things of the library.
await show();
await type('blur');
R.library = h.$$('.palette-row').some((r) => r.textContent.includes('Effect'));
// 4. Arrow keys move the choice; Escape closes.
h.key('ArrowDown', { target: h.$('.palette input') });
await h.sleep(40);
R.arrow = h.$$('.palette-row')[1].getAttribute('aria-selected') === 'true';
h.esc(h.$('.palette input'));
await h.sleep(120);
R.closed = !pal();
// 5. A workspace remembers the panels and brings them back.
B.setUi({ dock: 'history', dockHeight: 300 });
const saving = B.command('view.saveWorkspace');
const field = await h.until(() => h.$('.dialog input'));
field.value = 'Colour room';
field.dispatchEvent(new InputEvent('input', { bubbles: true }));
h.$$('.dialog button')
  .find((b) => b.textContent.trim() === 'Save')
  .click();
await saving;
await h.sleep(200);
B.setUi({ dock: null });
await h.sleep(100);
await show();
await type('colour room');
await enter();
R.workspace = !!h.$('.dock') && !pal();
const ok = Object.values(R).every(Boolean);
return { ok, ...R };
