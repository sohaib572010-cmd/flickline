// Colour versions, comparison line, default transition, pan and zoom, slow motion.
const R = {};
await h.until(() => h.$('.tl-body'));
const B = h.B();
const clips = () => B.state().clips;
const media = () => Object.values(clips()).filter((c) => c.kind.type === 'media' && !c.kind.audioOnly);
const track = B.state().tracks.find((t) => t.isMain);
const row = () =>
  media()
    .filter((c) => c.trackId === track.id)
    .sort((a, b) => a.start - b.start);
const main = row()[0];
const kind = () => clips()[main.id].kind;
const button = (text) => h.$$('.inspector button').find((b) => b.textContent.trim() === text);
const labelled = (label) => h.$(`[aria-label="${label}"]`);
B.setUi({ selection: [main.id], inspectorTab: 'adjustment' });
await h.until(() => h.$('.grade-bar'));
const adjust = (adjustment) => B.run({ type: 'setClipProps', id: main.id, patch: { kind: { adjustment } } });
// 1. Version B starts as a copy, changes alone, and A comes back unchanged.
await adjust({
  saturation: { base: 30 },
  curves: { hueSat: [{ x: 0.5, y: 0.9 }] },
});
button('B').click();
await h.sleep(150);
R.versionCopies = kind().adjustment.saturation.base === 30 && clips()[main.id].grades.active === 1;
await adjust({ saturation: { base: -50 }, curves: { hueSat: null } });
button('A').click();
await h.sleep(150);
R.versionBack = kind().adjustment.saturation.base === 30 && kind().adjustment.curves.hueSat?.length === 1;
button('B').click();
await h.sleep(150);
R.versionExact = kind().adjustment.saturation.base === -50 && !kind().adjustment.curves.hueSat?.length;
// 2. Reset of one group leaves the others alone.
await adjust({ exposure: { base: 20 } });
labelled('Reset color').click();
await h.sleep(150);
R.resetGroup = kind().adjustment.saturation.base === 0 && kind().adjustment.exposure.base === 20;
// 3. Matching writes the fitted values (fixed ones in the mock).
button('Use frame as reference').click();
await h.sleep(50);
h.$$('.inspector button')
  .find((b) => b.textContent.startsWith('Match to'))
  .click();
await h.sleep(200);
R.matched = kind().adjustment.temperature.base === 12 && kind().adjustment.contrast.base === 10;
// 4. Comparison line.
h.$('.grade-bar [aria-label="Compare before and after"]').click();
const line = await h.until(() => h.$('.compare-line'));
const x0 = line.getBoundingClientRect().left;
line.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
await h.sleep(60);
R.compareMoves = h.$('.compare-line').getBoundingClientRect().left > x0;
h.$('.grade-bar [aria-label="Compare before and after"]').click();
await h.sleep(60);
R.compareCloses = !h.$('.compare-line');
// 5. Slow motion choice.
B.setUi({ inspectorTab: 'speed' });
await h.sleep(100);
R.slowMotionChoice = h.$$('.inspector .section').some((s) => s.textContent.includes('Between frames'));
// 6. Pan and zoom writes keyframes over the clip and takes them back.
B.setUi({ inspectorTab: 'video', inspectorSub: { video: 'basic' } });
await h.sleep(100);
h.$$('.inspector .shead button')
  .find((b) => b.textContent.startsWith('Pan and zoom'))
  .click();
await h.sleep(60);
button('Zoom in').click();
await h.sleep(150);
R.zoomIn = kind().visual.scale.keyframes?.length === 2;
h.$$('.speed-presets button')
  .find((b) => b.textContent.trim() === 'None')
  .click();
await h.sleep(150);
R.zoomBack = !kind().visual.scale.keyframes?.length;
// 7. The default transition goes to every cut between the selected clips.
const all = row();
const cuts = all.slice(1).filter((c, i) => Math.abs(all[i].start + all[i].duration - c.start) < 1000).length;
B.setUi({ selection: all.map((c) => c.id) });
h.key('D', {
  code: 'KeyD',
  ctrlKey: true,
  shiftKey: true,
  target: document.body,
});
await h.sleep(250);
const placed = row().filter((c) => c.transitionOut?.kindId === 'tr.mix').length;
R.defaultTransition = cuts > 0 && placed === cuts;
R.ok = Object.values(R).every(Boolean);
return R;
