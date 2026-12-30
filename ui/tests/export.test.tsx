import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { setBackend } from '../src/core/ipc';
import type { Backend, ExportJob } from '../src/core/ipc/backend';
import { MOCK_CAPS } from '../src/core/ipc/mock';
import type { ExportSettings } from '../src/core/ipc/model';
import { PromptHost } from '../src/components/Prompt';
import { installExports } from '../src/core/store/exports';
import { setProject } from '../src/core/store/project';
import { setUi, ui } from '../src/core/store/ui';
import { ExportDialog } from '../src/features/export/ExportDialog';
import { ExportQueue } from '../src/features/export/ExportQueue';
import { DEFAULT, PRESETS, settle, toSettings, type Form } from '../src/features/export/form';

const target = {
  name: 'x',
  folder: '/v',
  range: null,
  canvas: { width: 1920, height: 1080 },
  fps: { num: 30, den: 1 },
  hwEncode: true,
};

const job = (id: string, state: ExportJob['state'], percent = 0): ExportJob =>
  ({
    id,
    name: id,
    path: `/videos/${id}.mp4`,
    projectId: 'p',
    state,
    progress: { percent, fps: 30, etaSecs: 3, frame: 15, total: 60, stage: 'video' },
    result: null,
    error: null,
  }) as unknown as ExportJob;

function setup(o: { exists?: boolean; jobs?: ExportJob[] } = {}) {
  const enqueueExport = vi.fn((_: ExportSettings) => Promise.resolve('job'));
  const exportAction = vi.fn(() => Promise.resolve());
  let push: (j: ExportJob[]) => void = () => undefined;
  setBackend({
    kind: 'tauri',
    estimateExport: vi.fn().mockResolvedValue(10_000_000),
    frameUrl: () => null,
    appPaths: vi.fn().mockResolvedValue({ exports: '/videos/Exports' }),
    exportCaps: vi.fn().mockResolvedValue(MOCK_CAPS),
    getSettings: vi.fn().mockResolvedValue({ performance: { hwEncode: true } }),
    checkMedia: vi.fn().mockResolvedValue(undefined),
    exportTarget: vi.fn((s: ExportSettings) =>
      Promise.resolve({ path: `${s.folder}/x.mp4`, folder: s.folder, exists: o.exists ?? false, freeName: 'x (2)' }),
    ),
    enqueueExport,
    exportAction,
    exportJobs: vi.fn().mockResolvedValue(o.jobs ?? []),
    onExportJobs: (f: (j: ExportJob[]) => void) => {
      push = f;
      return () => undefined;
    },
  } as unknown as Backend);
  localStorage.clear();
  return { enqueueExport, exportAction, push: (j: ExportJob[]) => push(j) };
}

afterEach(() => {
  cleanup();
  setUi('dialog', null);
  vi.restoreAllMocks();
});

const dialog = (): void => {
  setProject('name', 'Trip');
  render(() => (
    <>
      <ExportDialog onClose={() => undefined} />
      <PromptHost />
    </>
  ));
};
const exportButton = (): HTMLElement => screen.getByRole('button', { name: 'Export' });

describe('ExportDialog', () => {
  it('shows the real default folder', async () => {
    setup();
    dialog();
    await vi.waitFor(() => expect(screen.getByDisplayValue('/videos/Exports')).toBeTruthy());
  });

  it('hands the export to the queue once and shows the queue', async () => {
    const { enqueueExport } = setup();
    dialog();
    fireEvent.click(exportButton());
    fireEvent.click(exportButton());
    await vi.waitFor(() => expect(ui.dialog).toBe('exports'));
    expect(enqueueExport).toHaveBeenCalledTimes(1);
  });

  it('asks before replacing a file, and can keep both', async () => {
    const { enqueueExport } = setup({ exists: true });
    dialog();
    fireEvent.click(exportButton());
    fireEvent.click(await screen.findByRole('button', { name: /x \(2\)/ }));
    await vi.waitFor(() => expect(enqueueExport).toHaveBeenCalledTimes(1));
    expect(enqueueExport.mock.calls[0]?.[0]).toMatchObject({ name: 'x (2)', overwrite: false });
  });

  it('starts nothing when the question is cancelled', async () => {
    const { enqueueExport } = setup({ exists: true });
    dialog();
    fireEvent.click(exportButton());
    const replace = await screen.findByRole('button', { name: 'Replace' });
    const cancel = replace.parentElement?.querySelector('button');
    if (cancel) fireEvent.click(cancel);
    await new Promise((r) => setTimeout(r, 0));
    expect(enqueueExport).not.toHaveBeenCalled();
    fireEvent.click(exportButton());
    fireEvent.click(await screen.findByRole('button', { name: 'Replace' }));
    await vi.waitFor(() => expect(enqueueExport.mock.calls[0]?.[0]).toMatchObject({ overwrite: true }));
  });

  it('says why an export could not be queued and can be used again', async () => {
    const { enqueueExport } = setup();
    enqueueExport.mockRejectedValueOnce(new Error('disk full'));
    dialog();
    fireEvent.click(exportButton());
    await vi.waitFor(() => expect(exportButton()).toHaveProperty('disabled', false));
    expect(ui.dialog).toBeNull();
    fireEvent.click(exportButton());
    await vi.waitFor(() => expect(enqueueExport).toHaveBeenCalledTimes(2));
  });
});

describe('ExportQueue', () => {
  it('cancels the running export and keeps its row until the backend has ended it', async () => {
    const b = setup();
    const stop = installExports();
    render(() => <ExportQueue onClose={() => undefined} />);
    b.push([job('a', 'running', 25), job('b', 'queued')]);
    const cancel = (await screen.findAllByRole('button', { name: /cancel/i }))[0] as HTMLElement;
    fireEvent.click(cancel);
    expect(b.exportAction).toHaveBeenCalledWith('a', 'cancel');
    expect(screen.getByText(/a\.mp4/)).toBeTruthy();
    b.push([job('a', 'cancelled'), job('b', 'running', 1)]);
    await vi.waitFor(() => expect(screen.getAllByRole('button', { name: /cancel/i })).toHaveLength(1));
    stop();
  });
});

describe('export settings', () => {
  const settled = (p: Partial<Form>): Form => settle({ ...DEFAULT, ...p }, MOCK_CAPS);

  it('every preset gives settings the encoder list can make', () => {
    for (const p of PRESETS) {
      const f = settled(p.form);
      const s = toSettings(f, target);
      if (f.kind !== 'video') continue;
      const box = MOCK_CAPS.containers.find((c) => c.container === s.video?.container);
      expect(box?.codecs, p.name).toContain(s.video?.codec);
      if (s.audio) expect(box?.audio, p.name).toContain(s.audio.format);
    }
  });

  it('a container change takes a codec that fits', () => {
    const f = settled({ container: 'webm', codec: 'h264', audio: 'aac' });
    const box = MOCK_CAPS.containers.find((c) => c.container === 'webm');
    expect(box?.codecs).toContain(f.codec);
    expect(box?.audio).toContain(f.audio);
  });

  it('sizes are even', () => {
    const s = toSettings(settled({ size: 'custom', width: 641, height: 361 }), target);
    expect(s.video?.size?.every((v) => v % 2 === 0)).toBe(true);
  });
});
