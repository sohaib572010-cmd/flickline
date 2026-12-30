// Track headers keep their DOM nodes while the timeline changes: a header
// that is re-created on every edit loses focus, hover and running drags.
await h.until(() => h.$('.tl-head'));
const nodes = h.$$('.tl-head');
const btn = nodes[0].querySelector('button');
btn.focus();
const body = h.$('.tl-body');
const r = body.getBoundingClientRect();
h.wheel(body, r.left + 300, r.top + 60, { deltaX: 80 });
h.wheel(body, r.left + 300, r.top + 60, { deltaY: -120, ctrlKey: true });
await h.sleep(80);
h.click(nodes[nodes.length - 1].querySelector('button'));
await h.sleep(200);
const same = h.$$('.tl-head').length === nodes.length && nodes.every((n) => n.isConnected);
return {
  ok: same && document.activeElement === btn,
  same,
  focusKept: document.activeElement === btn,
};
