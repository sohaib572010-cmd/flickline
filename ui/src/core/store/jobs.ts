// Progress of background jobs (stabilization analysis, …) keyed by job id.
import { createStore } from 'solid-js/store';
import { api } from '../ipc';
import type { JobProgress } from '../ipc/backend';

const [jobs, setJobs] = createStore<Record<string, JobProgress | undefined>>({});
export { jobs };

/** Marks a job as started before the first backend event arrives. */
export function jobStarted(jobId: string, kind: string, mediaId?: string): void {
  setJobs(jobId, { jobId, kind, progress: 0, mediaId: mediaId ?? null });
}

/** Drops a job whose call returned; the backend may not have sent a last event. */
export const jobEnded = (jobId: string): void => setJobs(jobId, undefined);

/** Whether a job is running (started and neither finished nor failed). */
export function jobRunning(jobId: string): boolean {
  const j = jobs[jobId];
  return !!j && j.progress >= 0 && j.progress < 1;
}

let installed = false;
/** Subscribes to backend job events once. Finished jobs are dropped. */
export function installJobTracking(): () => void {
  if (installed) return () => undefined;
  installed = true;
  const un = api().onJobProgress((p) => setJobs(p.jobId, p.progress >= 1 || p.progress < 0 ? undefined : p));
  return () => {
    installed = false;
    un();
  };
}
