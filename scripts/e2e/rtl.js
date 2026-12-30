// The Arabic interface: laid out from the right, translated everywhere, no
// clipped buttons, and the timeline still runs from left to right.
await h.until(() => h.$('.tl-body'));
const B = h.B();
const out = {};
const add = (k, v) => (out[k] ??= []).push(v);
if (document.documentElement.dir !== 'rtl' || document.documentElement.lang !== 'ar') add('page', 'not right-to-left');
const x = (sel) => h.$(sel).getBoundingClientRect().left;
if (x('.asset-panel') < x('.inspector')) add('page', 'the media panel is not on the right');
if (getComputedStyle(h.$('.tl-body')).direction !== 'ltr') add('page', 'the timeline is mirrored');
const seen = new Set();
const report = (kind, where, text) => {
  if (seen.has(kind + text)) return;
  seen.add(kind + text);
  add(kind, `${where}: ${text.slice(0, 80)}`);
};
// Names from outside (devices, fonts, licences, files) stay as they are.
const FOREIGN = '.font-list, .diag, .mono, [dir=auto], [lang=en], option, .tl-body, input';
const scan = (where) => {
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const el = n.parentElement;
    const s = n.textContent.trim();
    if (!el?.offsetParent || el.closest(FOREIGN) || /[\u0600-\u06ff]/.test(s)) continue;
    if (/[A-Za-z]{3,} [a-z]{2,}/.test(s) && !/CLI project/.test(s)) report('english', where, s);
  }
  for (const b of document.querySelectorAll('button')) {
    if (!b.offsetParent || !b.textContent.trim() || getComputedStyle(b).textOverflow === 'ellipsis') continue;
    if (b.scrollWidth > b.clientWidth + 2 && getComputedStyle(b).overflow !== 'visible')
      report('clipped', where, b.textContent);
  }
  for (const d of document.querySelectorAll('.dialog, .menu')) {
    const r = d.getBoundingClientRect();
    if (r.left < 0 || r.right > innerWidth + 1) report('outside', where, d.className);
  }
};
for (let i = 0; i < 9; i++) {
  const t = document.querySelectorAll('.asset-panel [role=tab]')[i];
  if (!t) break;
  t.click();
  await h.sleep(120);
  scan(`panel ${i}`);
}
for (const type of ['media', 'text']) {
  const c = Object.values(B.state().clips).find((k) => k.kind.type === type);
  B.setUi({ selection: [c.id] });
  await h.sleep(200);
  const n = document.querySelectorAll('.inspector [role=tab]').length;
  for (let i = 0; i < n; i++) {
    document.querySelectorAll('.inspector [role=tab]')[i]?.click();
    await h.sleep(80);
    scan(`${type} ${i}`);
  }
}
for (const d of ['mixer', 'scopes', 'history']) {
  B.setUi({ dock: d });
  await h.sleep(150);
  scan(d);
}
B.setUi({ dock: null });
const dialogs = ['export', 'exports', 'still', 'package', 'timeline', 'notes', 'shortcuts', 'settings'];
dialogs.push('projectSettings', 'relink', 'cover', 'record', 'about', 'palette', 'diagnostics');
for (const d of dialogs) {
  B.setUi({ dialog: d });
  await h.sleep(180);
  scan(`dialog ${d}`);
}
B.setUi({ dialog: null });
return { ok: !Object.keys(out).length, ...out };
