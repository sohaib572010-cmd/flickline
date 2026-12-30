// Dialogs about whole projects: package, notes, earlier states.
import { For, Show, createResource, createSignal, type JSX } from 'solid-js';
import { Checkbox, Dialog, Select } from '../components/Controls';
import { askConfirm } from '../components/Prompt';
import { run } from '../core/actions';
import { api } from '../core/ipc';
import type { PackageReport, TimelineFormat } from '../core/ipc/backend';
import type { ProjectMeta } from '../core/ipc/model';
import { jobEnded, jobStarted } from '../core/store/jobs';
import { project } from '../core/store/project';
import { toast } from '../core/store/ui';
import { t } from '../core/i18n';
import { formatShort } from '../core/time';

export function PackageDialog(props: { onClose: () => void }): JSX.Element {
  const [kind, setKind] = createSignal<'zip' | 'folder'>('zip');
  const [trim, setTrim] = createSignal(false);
  const [unused, setUnused] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [report, setReport] = createSignal<PackageReport | null>(null);
  const start = async (): Promise<void> => {
    const folder = await api().pickFolder(t('Where should the package go?'));
    if (!folder) return;
    setBusy(true);
    jobStarted('package', 'package');
    try {
      setReport(await api().packageProject({ folder, zip: kind() === 'zip', trim: trim(), unused: unused() }));
    } catch (e) {
      const text = String(e);
      toast(/cancel/i.test(text) ? t('Packaging was cancelled') : text, /cancel/i.test(text) ? 'info' : 'error');
    } finally {
      setBusy(false);
      jobEnded('package');
    }
  };
  return (
    <Dialog
      title={t('Package project')}
      width={500}
      onClose={props.onClose}
      footer={
        <Show
          when={report()}
          fallback={
            <>
              <button class="btn" onClick={() => (busy() ? api().cancelJob('package') : props.onClose())}>
                {t('Cancel')}
              </button>
              <button class="btn primary" disabled={busy()} onClick={() => void start()}>
                {busy() ? t('Packaging…') : t('Choose folder…')}
              </button>
            </>
          }
        >
          {(r) => (
            <>
              <button class="btn" onClick={() => void api().revealInFolder(r().path)}>
                {t('Show in folder')}
              </button>
              <button class="btn primary" onClick={props.onClose}>
                {t('Close')}
              </button>
            </>
          )}
        </Show>
      }
    >
      <Show
        when={report()}
        fallback={
          <div class="form">
            <p class="muted" style={{ margin: 0 }}>
              {t(
                'Puts the project and every file it needs into one place: media, imported fonts, LUTs and stickers. Open it on another computer with “Open package”.',
              )}
            </p>
            <div class="frow">
              <span>{t('Save as')}</span>
              <Select
                aria-label={t('Save as')}
                value={kind()}
                onChange={setKind}
                options={[
                  { value: 'zip', label: t('One zip file') },
                  { value: 'folder', label: 'A folder' },
                ]}
              />
            </div>
            <Checkbox value={trim()} onChange={setTrim} label={t('Shorten long videos to the parts that are used')} />
            <Checkbox value={unused()} onChange={setUnused} label={t('Include media that no clip uses')} />
          </div>
        }
      >
        {(r) => (
          <>
            <p style={{ margin: '0 0 8px', 'overflow-wrap': 'anywhere' }}>
              {t('Saved {files} files ({r} MB) to {path}', {
                files: r().files,
                r: (r().bytes / 1e6).toFixed(0),
                path: r().path,
              })}
            </p>
            <Show when={r().missing.length}>
              <p>{t('These files were not found and are not in the package:')}</p>
              <ul>
                <For each={r().missing}>{(m) => <li>{m}</li>}</For>
              </ul>
            </Show>
          </>
        )}
      </Show>
    </Dialog>
  );
}

const FORMATS: { value: TimelineFormat; label: string; detail: string }[] = [
  {
    value: 'otio',
    label: t('OpenTimelineIO (.otio)'),
    detail: t('For DaVinci Resolve and other programs. Flickline can open it again with nothing lost.'),
  },
  {
    value: 'fcpxml',
    label: t('Final Cut Pro XML (.fcpxml)'),
    detail: t('For Final Cut Pro and DaVinci Resolve: cuts, layers, titles, speed, position and volume.'),
  },
  {
    value: 'edl',
    label: t('Edit decision list (.edl)'),
    detail: t('For almost every program: the cuts, dissolves and speed of the main track, and two sound tracks.'),
  },
];

/** What could not be carried over to or from another program. */
export function TransferNotes(props: {
  title: string;
  intro: string;
  notes: string[];
  onClose: () => void;
}): JSX.Element {
  return (
    <Dialog
      title={props.title}
      width={500}
      onClose={props.onClose}
      footer={
        <button class="btn primary" onClick={props.onClose}>
          {t('Close')}
        </button>
      }
    >
      <p style={{ margin: '0 0 8px', 'overflow-wrap': 'anywhere' }}>{props.intro}</p>
      <Show when={props.notes.length} fallback={<p>{t('Everything was carried over.')}</p>}>
        <p>{t('These things were changed or left out:')}</p>
        <ul>
          <For each={props.notes}>{(n) => <li>{n}</li>}</For>
        </ul>
      </Show>
    </Dialog>
  );
}

export function TimelineDialog(props: { onClose: () => void }): JSX.Element {
  const [format, setFormat] = createSignal<TimelineFormat>('otio');
  const [busy, setBusy] = createSignal(false);
  const [done, setDone] = createSignal<{ path: string; notes: string[] } | null>(null);
  const start = async (): Promise<void> => {
    setBusy(true);
    try {
      const out = await api().exportTimeline(format());
      const path = await api().saveText(t('Export timeline'), `${project.name}.${format()}`, out.text);
      if (path) setDone({ path, notes: out.notes });
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Show
      when={done()}
      fallback={
        <Dialog
          title={t('Export timeline')}
          width={500}
          onClose={props.onClose}
          footer={
            <>
              <button class="btn" onClick={props.onClose}>
                {t('Cancel')}
              </button>
              <button class="btn primary" disabled={busy()} onClick={() => void start()}>
                {t('Save…')}
              </button>
            </>
          }
        >
          <div class="form">
            <p class="muted" style={{ margin: 0 }}>
              {t(
                'Writes the edit itself, not a video, so that work can go on in another program. That program needs the same media files.',
              )}
            </p>
            <div class="frow">
              <span>{t('Format')}</span>
              <Select aria-label={t('Format')} value={format()} onChange={setFormat} options={FORMATS} />
            </div>
            <p class="muted" style={{ margin: 0 }}>
              {FORMATS.find((f) => f.value === format())?.detail}
            </p>
          </div>
        </Dialog>
      }
    >
      {(d) => (
        <TransferNotes
          title={t('Export timeline')}
          intro={t('Saved to {path}', { path: d().path })}
          notes={d().notes}
          onClose={props.onClose}
        />
      )}
    </Show>
  );
}

export function NotesDialog(props: { onClose: () => void }): JSX.Element {
  const [text, setText] = createSignal(project.notes);
  const save = async (): Promise<void> => {
    if (text() === project.notes || (await run({ type: 'setNotes', notes: text() }))) props.onClose();
  };
  return (
    <Dialog
      title={t('Project notes')}
      width={520}
      onClose={() => void save()}
      footer={
        <button class="btn primary" onClick={() => void save()}>
          {t('Done')}
        </button>
      }
    >
      <textarea
        class="field notes"
        dir="auto"
        aria-label={t('Project notes')}
        rows={12}
        value={text()}
        ref={(el) => queueMicrotask(() => el.focus())}
        onInput={(e) => setText(e.currentTarget.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === 'Escape') void save();
        }}
      />
    </Dialog>
  );
}

/** Earlier states of a project. Opening one makes a copy; the project itself stays as it is. */
export function BackupsDialog(props: {
  project: Pick<ProjectMeta, 'id' | 'name'>;
  onClose: () => void;
  onOpen: (id: string) => void;
}): JSX.Element {
  const [list] = createResource(() => api().listBackups(props.project.id));
  const open = async (at: number): Promise<void> => {
    const when = new Date(at).toLocaleString();
    const ok = await askConfirm(
      t('Open earlier state'),
      t('Open “{name}” as it was on {when} as a copy?', { name: props.project.name, when }),
      {
        ok: t('Open copy'),
      },
    );
    if (!ok) return;
    try {
      const id = await api().restoreBackup(props.project.id, at);
      props.onClose();
      props.onOpen(id);
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  return (
    <Dialog title={t('Earlier states of “{name}”', { name: props.project.name })} width={480} onClose={props.onClose}>
      <Show
        when={list()?.length}
        fallback={<p class="muted">{list.loading ? t('Loading…') : t('No earlier states are stored yet.')}</p>}
      >
        <div class="backup-list">
          <For each={list()}>
            {(b) => (
              <div class="backup-row">
                <span>{new Date(b.at).toLocaleString()}</span>
                <span class="muted">
                  {t('{duration}, {clipCount} clips', { duration: formatShort(b.duration), clipCount: b.clipCount })}
                </span>
                <button class="btn sm" onClick={() => void open(b.at)}>
                  {t('Open copy')}
                </button>
              </div>
            )}
          </For>
        </div>
      </Show>
    </Dialog>
  );
}
