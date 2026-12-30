// Source monitor: marks, three-point insert and overwrite, subclips.
const R = {};
await h.until(() => h.$('.tl-body'));
const B = h.B();
const S = 705600000;
const clips = () => Object.values(B.state().clips);
const media = Object.values(B.state().media).find((m) => m.info.hasAudio);
const asset = () => B.state().media[media.id];
const total = media.info.duration;
const near = (a, b, tol) => Math.abs(a - b) < tol * S;
const cmd = async (id) => {
  await B.command(id);
  await h.sleep(250);
};
B.setUi({ selection: [], sourcePreviewId: media.id });
await h.until(() => h.$('.source-bar'));
await h.sleep(150);
// 1. In and out mark the shown part.
const scrub = async (t) => {
  const el = h.$('.pscrub');
  const bar = el.getBoundingClientRect();
  const at = {
    clientX: bar.left + (bar.width * t * S) / total,
    clientY: bar.top + 9,
    button: 0,
    buttons: 1,
    pointerId: 1,
    bubbles: true,
  };
  el.dispatchEvent(new PointerEvent('pointerdown', at));
  el.dispatchEvent(new PointerEvent('pointerup', { ...at, buttons: 0 }));
  await h.sleep(80);
};
await scrub(1);
await cmd('play.setIn');
await scrub(3);
await cmd('play.setOut');
const marks = asset().marks;
R.marked = !!marks && near(marks.start, S, 0.1) && near(marks.duration, 2 * S, 0.15);
// 2. Insert puts just that part in and keeps the source open.
const ids = () => new Set(clips().map((c) => c.id));
const endOf = () => Math.max(...clips().map((c) => c.start + c.duration));
const before = ids();
const oldEnd = endOf();
B.setUi({ inPoint: null, outPoint: null });
await cmd('source.insert');
const added = clips().filter((c) => !before.has(c.id) && c.kind.type === 'media' && c.duration === marks.duration);
R.inserted = added.length >= 1 && added.every((c) => c.kind.media === media.id && c.kind.sourceIn === marks.start);
R.rippled = endOf() > oldEnd;
R.stillOpen = !!h.$('.source-bar');
await cmd('edit.undo');
R.undone = clips().length === before.size && endOf() === oldEnd;
// 3. Overwrite between the timeline's marks cuts to fit and moves nothing.
B.setUi({ inPoint: S, outPoint: 2 * S });
await cmd('source.overwrite');
R.overwritten = clips().some((c) => c.start === S && c.duration === S && c.kind.sourceIn === marks.start);
R.sameEnd = endOf() === oldEnd;
// 4. Sound only.
h.$('.source-bar [aria-label="Sound only"]').click();
const n = ids();
await cmd('source.append');
const sound = clips().filter((c) => !n.has(c.id));
R.soundOnly = sound.length === 1 && sound[0].kind.audioOnly === true;
// 5. A subclip is made of the marks and can be added by itself.
h.$('.source-bar [aria-label="New subclip from the marked part"]').click();
const ok = await h.until(() => h.$$('button').find((b) => b.textContent.trim() === 'Create'));
ok.click();
await h.sleep(250);
R.subclip = asset().subclips.length === 1 && !!h.$('.subclip');
// 6. Closing goes back to the timeline.
h.$('.src-banner .chip').click();
await h.sleep(200);
R.closed = !h.$('.source-bar');
const m = ids();
h.$('.subclip .icon-btn').click();
await h.sleep(250);
R.subclipAdded = clips().some((c) => !m.has(c.id) && c.duration === marks.duration);
if (Object.values(R).some((v) => !v))
  R.info = JSON.stringify({
    marks,
    added: added.length,
    sound: sound.length,
    end: endOf(),
    oldEnd,
  });
return { ok: !R.info, ...R };
