// Selecting by drawing a box over empty space.
import { project } from '../../../core/store/project';
import { select, ui } from '../../../core/store/ui';
import { rowH } from '../geometry';
import { timeAt, xOf, type Gesture, type Point, type Tl } from '../view';
import { useFx } from './run';

export function marqueeGesture(tl: Tl, p0: Point): Gesture {
  const before = [...ui.selection];
  // The corner stays with the content while the view scrolls.
  const t0 = timeAt(p0.x);
  const y0 = p0.y + ui.scrollY;
  const fx = useFx(tl);
  return {
    scroll: 'xy',
    move(p) {
      const cx = xOf(t0);
      const cy = y0 - ui.scrollY;
      const [ya, yb] = [Math.min(cy, p.y), Math.max(cy, p.y)];
      const t = timeAt(p.x);
      const [ta, tb] = [Math.min(t0, t), Math.max(t0, t)];
      const hit: string[] = [];
      for (const r of tl.rows()) {
        if (r.y + rowH(r) < ya || r.y > yb || project.tracks[r.id]?.locked) continue;
        for (const c of tl.shown().clips(r.id)) if (c.start < tb && c.start + c.duration > ta) hit.push(c.id);
      }
      let next = hit;
      if (p.shift) next = [...new Set([...before, ...hit])];
      else if (p.ctrl) {
        const set = new Set(hit);
        next = [...before.filter((id) => !set.has(id)), ...hit.filter((id) => !before.includes(id))];
      }
      if (next.length !== ui.selection.length || next.some((id, i) => ui.selection[i] !== id)) select(next);
      fx.set({ marquee: { x0: cx, y0: cy, x1: p.x, y1: p.y } });
    },
    end: fx.clear,
    cancel() {
      select(before);
      fx.clear();
    },
  };
}
