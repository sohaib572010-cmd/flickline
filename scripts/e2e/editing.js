// Context submenus, in-app prompts, Delete in timeline and media bin, motion blur panel.
const R = {};
const body = await h.until(() => h.$('.tl-body'));
const clips = () => h.B().state().clips;
const count = () => Object.keys(clips()).length;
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
const subPick = async (top, sub) => {
  h.ctxmenu(body, 300, 760);
  await h.sleep(60);
  menuItem(top).dispatchEvent(new MouseEvent('mouseenter'));
  await h.sleep(60);
  realClick(menuItem(sub));
  await h.sleep(250);
};
// seek to 2s by clicking the ruler
const br = body.getBoundingClientRect();
h.ptr(body, 'pointerdown', 275, 565);
h.ptr(body, 'pointerup', 275, 565);
await h.sleep(150);
// 1. Split through Edit submenu
const n0 = count();
await subPick('Edit', 'Split');
R.splitViaSubmenu = count() === n0 + 1;
// 2. Mirror through Edit submenu
await subPick('Edit', 'Mirror');
R.mirrorViaSubmenu = Object.values(clips()).some((c) => c.kind?.visual?.flipH === true);
// 3. Save preset -> in-app prompt
h.ctxmenu(body, 300, 760);
await h.sleep(60);
realClick(menuItem('Save as preset'));
await h.sleep(120);
// What it contains is asked first.
h.click(h.$$('.dialog button').find((b) => b.textContent.includes('Whole look')));
await h.sleep(120);
const input = h.$('.prompt-field input');
R.presetPromptShown = !!input;
if (input) {
  input.value = 'My preset';
  h.click(h.$$('.dialog footer button').find((b) => b.textContent.includes('Save')));
  await h.sleep(200);
}
R.presetPromptClosed = !h.$('.prompt-field');
// ... and it is offered in the library.
h.$('[data-tab=effects]').click();
await h.sleep(150);
h.$$('.subnav button')
  .find((b) => b.textContent === 'My presets')
  .click();
await h.sleep(150);
R.presetInLibrary = h.$$('.acard .name').some((n) => n.textContent === 'My preset');
h.$('[data-tab=import]').click();
await h.sleep(150);
// 4. Timeline Delete key removes the selected clip
h.ptr(body, 'pointerdown', 200, 760);
h.ptr(body, 'pointerup', 200, 760);
await h.sleep(100);
const n1 = count();
h.key('Delete', { target: document.body });
await h.sleep(250);
R.timelineDeleteKey = count() === n1 - 1;
// 5. Media panel: Delete key removes media (with confirm because it is used)
const card = h.$$('.acard.media')[1];
const mediaBefore = h.$$('.acard.media').length;
h.ptr(card, 'pointerdown', 0, 0);
card.click();
await h.sleep(80);
const nBeforeMediaDel = count();
h.key('Delete', { target: document.body });
await h.sleep(150);
const confirmBtn = h.$$('.dialog footer button').find((b) => b.textContent.includes('Remove'));
R.mediaDeleteConfirmShown = !!confirmBtn;
R.timelineUntouchedBeforeConfirm = count() === nBeforeMediaDel;
if (confirmBtn) {
  h.click(confirmBtn);
  await h.sleep(300);
}
R.mediaRemoved = h.$$('.acard.media').length === mediaBefore - 1;
R.toasts = h.toasts();
// 6. Motion blur panel on a video clip
const vclip = Object.values(clips()).find((c) => c.kind.type === 'media');
if (vclip) {
  const x = 160 + (vclip.start / 705600000) * 60 + 20;
  h.ptr(body, 'pointerdown', x, 760);
  h.ptr(body, 'pointerup', x, 760);
  await h.sleep(250);
  const sec = h.$$('.section').find((s) => s.querySelector('.shead')?.textContent.includes('Motion blur'));
  R.motionPanelShown = !!sec;
  const tog = sec?.querySelector('.shead .checkbox');
  if (tog) {
    h.click(tog);
    await h.sleep(250);
  }
  R.motionBlurValue = clips()[vclip.id]?.kind?.visual?.motionBlur;
}
R.ok =
  [
    'splitViaSubmenu',
    'mirrorViaSubmenu',
    'presetPromptShown',
    'presetPromptClosed',
    'presetInLibrary',
    'timelineDeleteKey',
    'mediaDeleteConfirmShown',
    'timelineUntouchedBeforeConfirm',
    'mediaRemoved',
    'motionPanelShown',
  ].every((k) => R[k] === true) && R.motionBlurValue === 0.5;
return R;
