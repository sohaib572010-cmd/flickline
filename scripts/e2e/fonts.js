// Font picker: script filter (Arabic), selection applies to the text clip, recent list.
const body = await h.until(() => h.$('.tl-body'));
h.ptr(body, 'pointerdown', 250, 708);
h.ptr(body, 'pointerup', 250, 708);
await h.sleep(300);
const id = h.B().state().selection[0];
const trigger = await h.until(() => h.$('.font-trigger'));
trigger.click();
await h.sleep(300);
const chips = h.$$('.font-scripts button').map((b) => b.textContent.trim());
const ar = h.$$('.font-scripts button').find((b) => b.textContent.includes('العربية'));
ar?.click();
await h.sleep(150);
const names = h.$$('.font-opt .font-name').map((e) => e.textContent.trim());
const pick = h.$$('.font-opt').find((e) => e.querySelector('.font-name')?.textContent.trim() === 'Vazirmatn');
pick?.click();
await h.sleep(300);
const family = h.B().state().clips[id]?.kind?.style?.fontFamily;
trigger.click();
await h.sleep(200);
const heads = h.$$('.font-head').map((e) => e.textContent.trim());
const ok =
  chips.includes('All') &&
  !!ar &&
  names.length > 0 &&
  names.includes('Vazirmatn') &&
  !names.includes('Liberation Mono') &&
  family === 'Vazirmatn' &&
  heads.includes('Recent');
return { ok, chips, names, family, heads };
