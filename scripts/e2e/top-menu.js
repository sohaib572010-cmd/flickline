// Every top-bar menu item (incl. nested submenus) runs without errors.
await h.until(() => h.$('.tl-body'));
const errs = [];
window.addEventListener('error', (e) => errs.push(e.message));
window.addEventListener('unhandledrejection', (e) => errs.push(String(e.reason)));
const realClick = (el) => {
  const b = el.getBoundingClientRect();
  const cx = b.left + b.width / 2,
    cy = b.top + b.height / 2;
  el.dispatchEvent(new MouseEvent('mousedown', { clientX: cx, clientY: cy, bubbles: true }));
  el.dispatchEvent(new MouseEvent('mouseup', { clientX: cx, clientY: cy, bubbles: true }));
  el.dispatchEvent(new MouseEvent('click', { clientX: cx, clientY: cy, bubbles: true }));
};
const openTop = async () => {
  // Opening another project builds the editor anew.
  await h.until(() => h.$('.menu-btn') && h.$('.tl-body'));
  const menuBtn = h.$('.menu-btn');
  menuBtn.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: 120, clientY: 18 }));
  await h.sleep(80);
  return h.$$('.menu')[0];
};
const items = (m) => (m ? Array.from(m.querySelectorAll('button.item')) : []);
const top = await openTop();
const tops = items(top).map((b) => b.textContent.trim());
document.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
await h.sleep(50);
const results = [];
const skip = /New project|Import|Home|Quit|Exit|Open folder/i;
for (const tl of tops) {
  let m = await openTop();
  const tb = items(m).find((b) => b.textContent.trim() === tl);
  if (!tb || tb.disabled) {
    document.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    continue;
  }
  tb.dispatchEvent(new MouseEvent('mouseenter'));
  await h.sleep(60);
  const subLabels = items(h.$$('.menu')[1]).map((b) => ({
    l: b.textContent.trim(),
    dis: b.disabled,
    sub: !!b.querySelector('.chev'),
  }));
  document.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
  await h.sleep(40);
  for (const s of subLabels) {
    if (s.dis || skip.test(s.l)) continue;
    m = await openTop();
    const tb2 = items(m).find((b) => b.textContent.trim() === tl);
    if (!tb2) {
      results.push({
        item: tl + ' > ' + s.l,
        dialog: 'MENU DID NOT OPEN',
        menusLeft: h.$$('.menu').length,
        toast: h.$('.dialog header')?.textContent,
      });
      h.key('Escape', { target: document.body });
      await h.sleep(80);
      continue;
    }
    tb2.dispatchEvent(new MouseEvent('mouseenter'));
    await h.sleep(50);
    const sb = items(h.$$('.menu')[1]).find((b) => b.textContent.trim() === s.l);
    if (!sb) {
      results.push({
        item: tl + ' > ' + s.l,
        dialog: 'SUB NOT FOUND',
        menusLeft: 0,
        toast: null,
      });
      continue;
    }
    let picked = s.l;
    if (s.sub) {
      sb.dispatchEvent(new MouseEvent('mouseenter'));
      await h.sleep(50);
      const leaf = items(h.$$('.menu')[2]).find((b) => !b.disabled);
      picked += ' > ' + leaf?.textContent.trim();
      if (leaf) realClick(leaf);
    } else realClick(sb);
    await h.sleep(200);
    const dialog = h.$('.dialog header')?.textContent.trim() ?? null;
    results.push({
      item: `${tl} > ${picked}`,
      menusLeft: h.$$('.menu').length,
      dialog,
      toast: h.toasts()[0] ?? null,
    });
    h.key('Escape', { target: document.body });
    await h.sleep(80);
    const close = h.$('.dialog .close');
    if (close) {
      close.click();
      await h.sleep(60);
    }
    document.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    await h.sleep(30);
  }
}
const ok =
  errs.length === 0 &&
  results.length >= 15 &&
  results.every((r) => r.menusLeft === 0 && !/DID NOT OPEN|NOT FOUND/.test(String(r.dialog)));
return { ok, tops, results, errs };
