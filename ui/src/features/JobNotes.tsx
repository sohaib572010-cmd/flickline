import { For, Show, type JSX } from 'solid-js';
import './export/export.css';
import { Icon } from '../components/Icon';
import { api } from '../core/ipc';
import type { JobProgress } from '../core/ipc/backend';
import { jobs } from '../core/store/jobs';
import { t } from '../core/i18n';
import { project } from '../core/store/project';

const NAMES: Record<string, string> = {
  import: t('Importing files'),
  sequence: t('Making a video of the pictures'),
  package: t('Packaging the project'),
  openPackage: t('Opening the package'),
  proxy: t('Making a proxy'),
  render: t('Rendering a part of the timeline'),
  smooth: t('Computing smooth slow motion'),
};

/** Long work in the background, in a corner of the window. */
export function JobNotes(): JSX.Element {
  const shown = (): JobProgress[] =>
    Object.values(jobs).filter((j): j is JobProgress => !!j && j.kind in NAMES && j.progress >= 0 && j.progress < 1);
  return (
    <Show when={shown().length}>
      <div class="job-notes" role="status">
        <For each={shown().map((j) => j.jobId)}>
          {(id) => (
            <Show when={jobs[id]}>
              {(j) => (
                <div class="job-note">
                  <span title={project.media[j().mediaId ?? '']?.name}>{NAMES[j().kind]}</span>
                  <button
                    class="icon-btn"
                    title={t('Cancel')}
                    aria-label={t('Cancel: {kind}', { kind: NAMES[j().kind] })}
                    onClick={() => api().cancelJob(id)}
                  >
                    <Icon name="X" size={13} />
                  </button>
                  <div class="progress">
                    <div style={{ width: `${j().progress * 100}%` }} />
                  </div>
                </div>
              )}
            </Show>
          )}
        </For>
      </div>
    </Show>
  );
}
