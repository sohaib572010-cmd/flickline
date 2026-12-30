// Editing shortcuts work while an inspector control has the focus; text fields
// keep their own keys.
await h.until(() => h.$('.tl-body'));
h.fakeCapture();
const n0 = Object.keys(h.state().clips).length;
h.key('a', { ctrlKey: true, target: h.$('.tl-body') });
await h.sleep(150);
const clip = h.state().selection[0];
const field = await h.until(() => h.$('.inspector .numfield input, .inspector textarea'));
h.click(h.$('.inspector .slider') ?? h.$('.inspector'));
field.focus();
h.key('Delete', { target: field });
h.key('b', { ctrlKey: true, target: field });
await h.sleep(150);
const kept = Object.keys(h.state().clips).length === n0;
field.blur();
await h.sleep(50);
const slider = h.$('.inspector .slider');
(slider ?? document.body).focus?.();
h.key('Delete', { target: slider ?? document.body });
await h.sleep(300);
const deleted = Object.keys(h.state().clips).length < n0;
h.key('z', { ctrlKey: true, target: document.body });
await h.sleep(300);
const undone = Object.keys(h.state().clips).length === n0;
return { ok: kept && deleted && undone, clip, kept, deleted, undone };
