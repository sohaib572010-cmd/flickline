// Paint times of the timeline, for the performance scripts.
import { project } from '../../core/store/project';
import { setUi, ui } from '../../core/store/ui';

declare const __FLICKLINE_MOCK__: boolean;

/** Per-layer paint times of the last frame. */
export const lastBreakdown = { bg: 0, content: 0, overlay: 0 };

export interface TimelineBenchResult {
  frames: number;
  p50: number;
  p95: number;
  max: number;
  mean: number;
  over8ms: number;
  clips: number;
  meanLayers: { bg: number; content: number; overlay: number };
}

/**
 * Debug hook for the headless performance harness (scripts/bench-timeline.py):
 * scrolls and zooms the timeline for `frames` animation frames, timing every
 * full repaint (background + clips + overlay). Mock/dev builds only.
 */
export function installBenchHook(repaint: () => number): void {
  if (!__FLICKLINE_MOCK__ && !import.meta.env.DEV && !import.meta.env.VITE_BENCH) return;
  const w = window as unknown as { __flicklineBench?: Record<string, unknown> };
  w.__flicklineBench = {
    ...w.__flicklineBench,
    timeline: (frames = 600): Promise<TimelineBenchResult> =>
      new Promise((resolve) => {
        const samples: number[] = [];
        const layers = { bg: 0, content: 0, overlay: 0 };
        const z0 = ui.pxPerSec;
        let i = 0;
        const step = (): void => {
          // Alternate horizontal scrolling and zooming like a user would.
          const phase = Math.floor(i / 150) % 2;
          if (phase === 0) setUi('scrollX', (i % 150) * 40);
          else setUi('pxPerSec', z0 * (1 + 0.5 * Math.sin(i / 10)));
          samples.push(repaint());
          layers.bg += lastBreakdown.bg;
          layers.content += lastBreakdown.content;
          layers.overlay += lastBreakdown.overlay;
          if (++i < frames) requestAnimationFrame(step);
          else {
            setUi({ pxPerSec: z0, scrollX: 0 });
            const sorted = [...samples].sort((a, b) => a - b);
            const q = (p: number): number => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? 0;
            resolve({
              frames,
              p50: q(0.5),
              p95: q(0.95),
              max: sorted[sorted.length - 1] ?? 0,
              mean: samples.reduce((a, b) => a + b, 0) / samples.length,
              over8ms: samples.filter((x) => x > 8).length,
              clips: Object.keys(project.clips).length,
              meanLayers: {
                bg: layers.bg / frames,
                content: layers.content / frames,
                overlay: layers.overlay / frames,
              },
            });
          }
        };
        requestAnimationFrame(step);
      }),
  };
}
