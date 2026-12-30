// No NaN/undefined values in any inspector tab (video and text clips).
const body = await h.until(() => h.$('.tl-body'));
const out = {};
const scan = async (label, x, y) => {
  h.ptr(body, 'pointerdown', x, y);
  h.ptr(body, 'pointerup', x, y);
  await h.sleep(250);
  const tabs = h
    .$$('.inspector [role=tab], .card [role=tablist] [role=tab]')
    .filter((t) => t.closest('.card') === h.$$('.card')[2]);
  const res = [];
  const top = h.$$('.card')[2].querySelectorAll('[role=tablist]')[0];
  const topTabs = top ? Array.from(top.querySelectorAll('[role=tab]')) : [];
  for (const t of topTabs) {
    t.click();
    await h.sleep(150);
    const subList = h.$$('.card')[2].querySelectorAll('[role=tablist]')[1];
    const subs = subList ? Array.from(subList.querySelectorAll('[role=tab]')) : [null];
    for (const s of subs) {
      if (s) {
        s.click();
        await h.sleep(150);
      }
      const card = h.$$('.card')[2];
      const nan = Array.from(card.querySelectorAll('input, .numfield, span, div'))
        .filter((e) => e.children.length === 0 && /NaN|undefined|\[object/.test((e.value ?? '') + ' ' + e.textContent))
        .map((e) => (e.closest('.prow, .property-row, .row')?.textContent ?? e.textContent).trim().slice(0, 60));
      if (nan.length)
        res.push({
          tab: t.textContent.trim(),
          sub: s?.textContent.trim(),
          nan: [...new Set(nan)],
        });
    }
  }
  out[label] = {
    tabs: topTabs.map((t) => t.textContent.trim()),
    problems: res,
  };
};
await scan('video', 200, 760);
await scan('text', 250, 708);
out.toasts = h.toasts();
out.ok = out.video.problems.length === 0 && out.text.problems.length === 0;
return out;
