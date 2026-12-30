import { For, Show, type JSX } from 'solid-js';
import { runCommand } from '../../core/commands/registry';
import './export.css';
import { Dialog } from '../../components/Controls';
import { Icon, type IconName } from '../../components/Icon';
import { api } from '../../core/ipc';
import type { ExportAction, ExportJob } from '../../core/ipc/backend';
import { exportAction, exportJobs, openJobs } from '../../core/store/exports';
import { project } from '../../core/store/project';
import { toast } from '../../core/store/ui';
import { ltr, t } from '../../core/i18n';
import { baseName } from '../../core/util';

const clock = (s: number): string => {
  const v = Math.max(0, Math.round(s));
  return v >= 3600
    ? t('{h} h {min} min', { h: Math.floor(v / 3600), min: Math.floor((v % 3600) / 60) })
    : v >= 60
      ? t('{min} min {s} s', { min: Math.floor(v / 60), s: v % 60 })
      : `${v} s`;
};
const mb = (n: number): string => ltr(n >= 1e9 ? `${(n / 1e9).toFixed(2)} GB` : `${(n / 1e6).toFixed(1)} MB`);

function status(j: ExportJob): string {
  switch (j.state) {
    case 'queued':
      return t('Waiting');
    case 'running':
      return j.progress.total
        ? t('{percent}% · {fps} fps · {time} left', {
            percent: j.progress.percent.toFixed(0),
            fps: j.progress.fps.toFixed(0),
            time: clock(j.progress.etaSecs),
          })
        : t('Starting…');
    case 'paused':
      return t('Paused at {j}%', { j: j.progress.percent.toFixed(0) });
    case 'cancelled':
      return t('Cancelled');
    case 'failed':
      return j.error ?? t('Failed');
    case 'done':
      return j.result
        ? t('{summary} · {size} · {speed}× real time', {
            summary: ltr(j.result.summary),
            size: mb(j.result.size),
            speed: j.result.realtimeFactor.toFixed(1),
          })
        : t('Done');
  }
}

function Job(props: { j: ExportJob; first: boolean; last: boolean }): JSX.Element {
  const act = (label: string, icon: IconName, action: ExportAction): JSX.Element => (
    <button class="icon-btn" title={label} aria-label={label} onClick={() => exportAction(props.j, action)}>
      <Icon name={icon} size={14} />
    </button>
  );
  const show = (f: Promise<void>): void => void f.catch((e: unknown) => toast(String(e), 'error'));
  const over = (): boolean => ['done', 'failed', 'cancelled'].includes(props.j.state);
  return (
    <li class={`export-job ${props.j.state}`}>
      <div class="what">
        <b title={props.j.path}>{baseName(props.j.path)}</b>
        <span class="muted">{props.j.projectName}</span>
      </div>
      <div class="acts">
        <Show when={props.j.state === 'done'}>
          <button class="btn sm" onClick={() => show(api().openPath(props.j.path))}>
            <Icon name="Play" size={12} /> {t('Play')}
          </button>
          <button class="btn sm" onClick={() => show(api().revealInFolder(props.j.path))}>
            <Icon name="FolderOpen" size={12} /> {t('Folder')}
          </button>
        </Show>
        <Show when={props.j.state === 'queued'}>
          <Show when={!props.first}>{act(t('Earlier'), 'ArrowUp', 'up')}</Show>
          <Show when={!props.last}>{act(t('Later'), 'ArrowDown', 'down')}</Show>
        </Show>
        <Show when={props.j.state === 'running'}>{act(t('Pause'), 'Pause', 'pause')}</Show>
        <Show when={props.j.state === 'paused'}>{act(t('Resume'), 'Play', 'resume')}</Show>
        <Show when={props.j.state === 'failed' || props.j.state === 'cancelled'}>
          {act(t('Try again'), 'RotateCw', 'retry')}
        </Show>
        <Show when={over()} fallback={act(t('Cancel'), 'X', 'cancel')}>
          {act(t('Remove from the list'), 'X', 'remove')}
        </Show>
      </div>
      <Show when={props.j.state === 'running' || props.j.state === 'paused'}>
        <div
          class="progress"
          role="progressbar"
          aria-valuenow={Math.round(props.j.progress.percent)}
          aria-label={baseName(props.j.path)}
        >
          <div style={{ width: `${props.j.progress.percent}%` }} />
        </div>
      </Show>
      <span class={props.j.state === 'failed' ? 'fail' : 'muted'}>{status(props.j)}</span>
      <Show when={props.j.result?.notice}>{(n) => <span class="muted">{n()}</span>}</Show>
      <Show when={props.j.sharesPreview && props.j.state === 'running'}>
        <span class="muted">{t('Little memory is free, so the preview waits until this export is finished.')}</span>
      </Show>
    </li>
  );
}

export function ExportQueue(props: { onClose: () => void }): JSX.Element {
  const waiting = (): ExportJob[] => exportJobs().filter((j) => j.state === 'queued');
  return (
    <Dialog
      title={t('Exports')}
      width={600}
      onClose={props.onClose}
      footer={
        <>
          <Show when={openJobs().length}>
            <span class="muted export-sum">{t('You can go on editing while this runs.')}</span>
          </Show>
          <Show when={project.open}>
            <button class="btn" onClick={() => void runCommand('file.export')}>
              {t('New export…')}
            </button>
          </Show>
          <button class="btn primary" onClick={props.onClose}>
            {openJobs().length ? t('Go on editing') : t('Close')}
          </button>
        </>
      }
    >
      <Show when={exportJobs().length} fallback={<p class="muted">{t('Nothing is being exported.')}</p>}>
        <ul class="export-jobs">
          <For each={exportJobs().map((j) => j.id)}>
            {(id) => (
              <Show when={exportJobs().find((j) => j.id === id)}>
                {(j) => <Job j={j()} first={waiting()[0]?.id === id} last={waiting().at(-1)?.id === id} />}
              </Show>
            )}
          </For>
        </ul>
      </Show>
    </Dialog>
  );
}
