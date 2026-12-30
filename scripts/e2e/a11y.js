// Every control in the editor and its dialogs has a name, and every button that
// shows only an icon has a tooltip.
await h.until(() => h.$('.tl-body'));
const B = h.B();
const all = (sel) => Array.from(document.querySelectorAll(sel));
const out = {};
const name = (b) =>
  b.getAttribute('aria-label') ||
  b.getAttribute('title') ||
  b.textContent.trim() ||
  b.labels?.[0]?.textContent.trim() ||
  b.getAttribute('placeholder');
const seen = new Set();
const scan = (where) => {
  const bad = [];
  for (const b of all('button, input, select, textarea, [role=button], [role=slider], [tabindex="0"]')) {
    if (!b.offsetParent) continue;
    // Tooltips come from the name when the pointer arrives.
    b.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
    const n = name(b);
    const role = b.getAttribute('role');
    let what = '';
    if (!n || /NaN|undefined/.test(n)) what = `no name: ${b.outerHTML.slice(0, 120)}`;
    else if (
      b.tagName === 'BUTTON' &&
      !b.textContent.trim() &&
      !b.title &&
      !['switch', 'checkbox', 'radio'].includes(role)
    )
      what = `no tooltip: ${n}`;
    if (what && !seen.has(what)) {
      seen.add(what);
      bad.push(what);
    }
  }
  if (bad.length) out[where] = bad;
};
const each = async (sel, where) => {
  const n = all(sel).length;
  for (let i = 0; i < n; i++) {
    const t = all(sel)[i];
    if (!t) break;
    t.click();
    await h.sleep(90);
    scan(`${where} ${t.textContent.trim()}`);
  }
};
scan('editor');
await each('.asset-panel [role=tab], .left-tabs button', 'panel');
for (const type of ['media', 'text']) {
  const c = Object.values(B.state().clips).find((x) => x.kind.type === type);
  B.setUi({ selection: [c.id] });
  await h.sleep(200);
  scan(type);
  await each('.inspector [role=tab]', type);
}
for (const d of ['mixer', 'scopes', 'history']) {
  B.setUi({ dock: d });
  await h.sleep(200);
  scan(d);
}
B.setUi({ dock: null, keyframePanel: true });
await h.sleep(150);
scan('keyframes');
B.setUi({ keyframePanel: false });
const dialogs = ['export', 'exports', 'still', 'package', 'timeline', 'notes', 'shortcuts', 'settings'];
dialogs.push('projectSettings', 'relink', 'cover', 'record', 'about', 'palette', 'diagnostics');
for (const d of dialogs) {
  B.setUi({ dialog: d });
  await h.sleep(220);
  scan(`dialog ${d}`);
}
B.setUi({ dialog: null });
// The focus goes into a dialog, stays there and comes back.
const body = h.$('.tl-body');
body.focus();
B.setUi({ dialog: 'about' });
await h.sleep(150);
const box = h.$('.dialog');
const inside = box.contains(document.activeElement);
const buttons = Array.from(box.querySelectorAll('button'));
buttons[buttons.length - 1].focus();
h.key('Tab', { target: document.activeElement });
const wrapped = document.activeElement === buttons[0];
B.setUi({ dialog: null });
await h.sleep(100);
if (!inside || !wrapped || document.activeElement !== body)
  out.focus = [inside, wrapped, document.activeElement.className];
// Clips can be reached with the keyboard, and are read out.
B.setUi({ selection: [] });
const go = async (k) => {
  h.key(k, { ctrlKey: true, code: k, target: body });
  await h.sleep(60);
};
await go('ArrowRight');
const first = B.state().selection[0];
await go('ArrowDown');
await go('ArrowRight');
const second = B.state().selection[0];
await go('ArrowUp');
const above = B.state().selection[0];
const said = h.$('.tl-card .sr-only, .timeline-card .sr-only').textContent;
if (!first || first === second || above === second || !said) out.keyboard = [first, second, above, said];
return { ok: !Object.keys(out).length, controls: all('button').length, ...out };
