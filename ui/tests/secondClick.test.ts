// The second click of a double click on a project card must not reach the editor.
import { afterEach, expect, it, vi } from 'vitest';
import { ignoreSecondClick } from '../src/core/secondClick';

const press = (x: number, y: number) => {
  for (const n of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'])
    document.body.dispatchEvent(new MouseEvent(n, { clientX: x, clientY: y, bubbles: true, cancelable: true }));
};

afterEach(() => vi.useRealTimers());

it('ignores one more press at the same place within a double click', () => {
  vi.useFakeTimers();
  const hits = vi.fn();
  document.body.addEventListener('click', hits);
  press(100, 100);
  expect(hits).toHaveBeenCalledTimes(1);
  ignoreSecondClick();
  vi.advanceTimersByTime(150);
  press(102, 101);
  expect(hits).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(500);
  press(102, 101);
  expect(hits).toHaveBeenCalledTimes(2);

  // A press somewhere else is meant.
  vi.advanceTimersByTime(1000);
  press(100, 100);
  ignoreSecondClick();
  press(300, 100);
  expect(hits).toHaveBeenCalledTimes(4);

  // Opened by keyboard: nothing to ignore.
  vi.advanceTimersByTime(2000);
  ignoreSecondClick();
  press(300, 100);
  expect(hits).toHaveBeenCalledTimes(5);
  document.body.removeEventListener('click', hits);
});
