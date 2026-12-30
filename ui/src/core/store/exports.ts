// The export queue as the backend reports it.
import { createSignal } from 'solid-js';
import { api } from '../ipc';
import type { ExportAction, ExportJob } from '../ipc/backend';
import { baseName } from '../util';
import { t } from '../i18n';
import { setUi, toast, ui } from './ui';

const [jobs, setJobs] = createSignal<ExportJob[]>([]);
export { jobs as exportJobs };

export const openJobs = (): ExportJob[] => jobs().filter((j) => j.state === 'queued' || j.state === 'running');
export const runningJob = (): ExportJob | undefined => jobs().find((j) => j.state === 'running');

function take(next: ExportJob[]): void {
  const before = new Map(jobs().map((j) => [j.id, j.state]));
  setJobs(next);
  for (const j of next) {
    const was = before.get(j.id);
    if (!was || was === j.state || ui.dialog === 'exports') continue;
    if (j.state === 'done') toast(t('Exported {path}', { path: baseName(j.path) }));
    if (j.state === 'failed')
      toast(t('Export of {path} failed: {error}', { path: baseName(j.path), error: j.error ?? '' }), 'error');
  }
}

export function installExports(): () => void {
  const un = api().onExportJobs(take);
  void api()
    .exportJobs()
    .then((list) => jobs().length || setJobs(list))
    .catch(() => undefined);
  return un;
}

export function exportAction(j: ExportJob, action: ExportAction): void {
  void api()
    .exportAction(j.id, action)
    .catch((e: unknown) => toast(String(e), 'error'));
}

export const showExports = (): void => setUi({ dialog: 'exports', exportSelectedOnly: false });
