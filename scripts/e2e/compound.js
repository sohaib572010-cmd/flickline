// A compound clip opened in place: edit inside, go back, undo across levels.
const R = {};
await h.until(() => h.$('.tl-body'));
const B = h.B();
const S = 705600000;
const clips = () => Object.values(B.state().clips);
const cmd = async (id) => {
  await B.command(id);
  await h.sleep(300);
};
const count = clips().length;
const main = B.state().tracks.find((t) => t.isMain);
const row = clips()
  .filter((c) => c.trackId === main.id)
  .sort((a, b) => a.start - b.start);
await B.run({ type: 'createCompound', ids: row.map((c) => c.id) });
await h.sleep(150);
const compound = clips().find((c) => c.kind.type === 'compound');
const inner = () =>
  clips()
    .find((c) => c.id === compound.id)
    ?.kind.timeline.tracks.flatMap((t) => t.clips).length;
const outside = clips().length;
const had = inner();
// 1. Opens in place, with a trail above the tracks.
B.setUi({ selection: [compound.id] });
await cmd('clip.openCompound');
R.trail = !!h.$('.tl-scope') && h.$('.tl-scope').textContent.includes('Main timeline');
R.inside = clips().length === had && B.state().scope.length === 1;
// 2. Edits inside work as outside.
const first = clips().sort((a, b) => a.start - b.start)[0];
await B.run({
  type: 'split',
  time: S,
  scope: { type: 'clips', ids: [first.id] },
});
await h.sleep(150);
R.split = clips().length > had;
const now = clips().length;
// 3. Back: one clip; the edit stayed inside.
h.$$('.tl-scope button')
  .find((b) => b.textContent === 'Main timeline')
  .click();
await h.sleep(300);
R.back = clips().length === outside && !h.$('.tl-scope');
R.kept = inner() === now;
// 4. Undo from outside takes back what was done inside.
await cmd('edit.undo');
R.undoInside = inner() === had;
// 5. Undo inside a compound that vanishes with it leaves it.
B.setUi({ selection: [compound.id] });
await cmd('clip.openCompound');
await cmd('edit.undo');
R.undoLeaves = !h.$('.tl-scope') && clips().length === count;
// 6. And redo brings it back, still editable.
await cmd('edit.redo');
R.redo = clips().length === outside && inner() === had;
if (Object.values(R).some((v) => !v)) R.info = JSON.stringify({ count, outside, now: clips().length, had });
return { ok: !R.info, ...R };
