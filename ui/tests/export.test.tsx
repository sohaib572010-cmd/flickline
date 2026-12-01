import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { setBackend } from '../src/core/ipc';
import type { Backend } from '../src/core/ipc/backend';
import type { ExportResult, ExportSettings, Progress } from '../src/core/ipc/model';
import { ExportDialog } from '../src/features/export/ExportDialog';

function deferred<T>(): { promise: Promise<T>; resolve: (v: T) => void; reject: (e: Error) => void } {
  let resolve!: (v: T) => void;
  let reject!: (e: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('ExportDialog cancellation', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('waits for cancelExport to terminate before allowing a second export', async () => {
    const firstExport = deferred<ExportResult>();
    const cancelGate = deferred<undefined>();
    let exportCalls = 0;

    const startExport = vi.fn((s: ExportSettings, onProgress: (p: Progress) => void): Promise<ExportResult> => {
      exportCalls += 1;
      if (exportCalls === 1) {
        onProgress({ percent: 25, fps: 30, etaSecs: 3, frame: 15, total: 60, stage: 'video' });
        return firstExport.promise;
      }
      onProgress({ percent: 100, fps: 60, etaSecs: 0, frame: 60, total: 60, stage: 'done' });
      return Promise.resolve({
        path: `${s.folder}/${s.name}.mp4`,
        frames: 60,
        seconds: 1,
        encoder: 'libx264',
        realtimeFactor: 2,
      });
    });

    const cancelExport = vi.fn(async (): Promise<void> => {
      await cancelGate.promise;
    });

    setBackend({
      kind: 'tauri',
      estimateExport: vi.fn().mockResolvedValue(10_000_000),
      exportFrame: vi.fn().mockResolvedValue(''),
      startExport,
      cancelExport,
    } as unknown as Backend);

    render(() => <ExportDialog onClose={() => undefined} />);

    // Start first render.
    const exportBtn = screen.getByRole('button', { name: 'Export' });
    fireEvent.click(exportBtn);
    await Promise.resolve();
    expect(startExport).toHaveBeenCalledTimes(1);

    // Only one Cancel button should be present while exporting.
    const cancelBtn = screen.getByRole('button', { name: 'Cancel' });

    // Click Cancel: button becomes disabled ("Cancelling…") and Export stays hidden until cancelExport resolves.
    fireEvent.click(cancelBtn);
    expect(cancelExport).toHaveBeenCalledTimes(1);
    const cancellingBtn = screen.getByRole<HTMLButtonElement>('button', { name: 'Cancelling…' });
    expect(cancellingBtn.disabled).toBe(true);
    expect(screen.queryByRole('button', { name: 'Export' })).toBeNull();

    // Even if startExport rejects before cancelExport finishes, Export must remain hidden until cancelExport resolves.
    firstExport.reject(new Error('export cancelled'));
    await Promise.resolve();
    await Promise.resolve();
    expect(screen.queryByRole('button', { name: 'Export' })).toBeNull();

    // Once cancelExport resolves, Export re-appears and a second render succeeds cleanly.
    cancelGate.resolve(undefined);
    await Promise.resolve();
    await Promise.resolve();

    const exportBtn2 = await screen.findByRole('button', { name: 'Export' });
    fireEvent.click(exportBtn2);
    await Promise.resolve();
    await Promise.resolve();
    expect(startExport).toHaveBeenCalledTimes(2);
    expect(await screen.findByRole('button', { name: 'Play' })).toBeTruthy();
  });
});
