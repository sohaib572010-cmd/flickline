// A window with nothing but the picture, for a second screen. It reads the
// same frames as the player of the main window and follows the same clock.
import { onCleanup, onMount, type JSX } from 'solid-js';
import { api } from '../../core/ipc';
import { fitSize } from '../../core/scene';
import { clockNow, onClockSync, playing } from '../../core/store/playback';
import { t } from '../../core/i18n';
import { FrameRing, I420Presenter } from './presenter';

export function PlayerWindow(): JSX.Element {
  let canvas!: HTMLCanvasElement;
  onMount(() => {
    const ring = new FrameRing();
    const presenter = I420Presenter.create(canvas);
    let last = -1;
    let size = { w: 16, h: 9 };
    const draw = (): void => {
      const { width, height } = canvas;
      const [w, h] = fitSize(size.w, size.h, width, height);
      presenter?.draw(width, height, (width - w) / 2, (height - h) / 2, w, h);
    };
    const present = (): void => {
      const f = ring.pick(clockNow(), playing());
      if (!f || f.seq === last || f.kind !== 'i420') return;
      last = f.seq;
      size = { w: f.width, h: f.height };
      presenter?.upload(f);
      draw();
    };
    const layout = (): void => {
      const dpr = window.devicePixelRatio || 1;
      canvas.width = Math.max(1, Math.round(window.innerWidth * dpr));
      canvas.height = Math.max(1, Math.round(window.innerHeight * dpr));
      api().playerWindow.resized(canvas.width, canvas.height);
      draw();
    };
    layout();
    window.addEventListener('resize', layout);
    let raf = 0;
    const loop = (): void => {
      raf = requestAnimationFrame(loop);
      present();
    };
    loop();
    const offFrames = api().frames.subscribe((f) => {
      if (ring.push(f) || !playing()) present();
    });
    const offClock = api().onClock(onClockSync);
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'f' || e.key === 'F11') void api().playerWindow.fullscreen();
      else if (e.key === 'Escape') void api().playerWindow.fullscreen(false);
      else if (e.key === ' ') {
        if (playing()) api().pause();
        else api().play(1);
      } else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    onCleanup(() => {
      window.removeEventListener('resize', layout);
      window.removeEventListener('keydown', onKey);
      cancelAnimationFrame(raf);
      offFrames();
      offClock();
    });
  });
  return (
    <canvas
      ref={canvas}
      class="player-window"
      title={t('Double-click for full screen')}
      onDblClick={() => void api().playerWindow.fullscreen()}
    />
  );
}
