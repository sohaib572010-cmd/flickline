import { For, Show, createResource, createSignal, type JSX } from 'solid-js';
import { TopBar } from '../../app/TopBar';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { AspectPreset, ProjectMeta } from '../../core/ipc/model';
import { freeName, newProject, openProject, openTutorial } from '../../app/App';
import { BackupsDialog, TransferNotes } from '../ProjectDialogs';
import { jobEnded, jobStarted } from '../../core/store/jobs';
import { addMedia, importMedia } from '../../core/actions';
import { toast } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { baseName } from '../../core/util';
import { ltr, t } from '../../core/i18n';
import { askConfirm, askText } from '../../components/Prompt';

interface CanvasPreset {
  label: string;
  detail: string;
  width: number;
  height: number;
  aspect: AspectPreset;
}

const CANVAS_PRESETS: CanvasPreset[] = [
  { label: t('16:9 Landscape'), detail: '1920 × 1080', width: 1920, height: 1080, aspect: '16:9' },
  { label: t('16:9 Landscape 4K'), detail: '3840 × 2160', width: 3840, height: 2160, aspect: '16:9' },
  { label: t('9:16 Portrait'), detail: '1080 × 1920', width: 1080, height: 1920, aspect: '9:16' },
  { label: t('1:1 Square'), detail: '1080 × 1080', width: 1080, height: 1080, aspect: '1:1' },
  { label: t('4:3 Standard'), detail: '1440 × 1080', width: 1440, height: 1080, aspect: '4:3' },
  { label: t('21:9 Cinema'), detail: '2560 × 1080', width: 2560, height: 1080, aspect: '21:9' },
];

const MEDIA_EXTS = [
  'mp4',
  'mov',
  'mkv',
  'webm',
  'avi',
  'm4v',
  'png',
  'jpg',
  'jpeg',
  'webp',
  'gif',
  'mp3',
  'wav',
  'flac',
  'm4a',
  'ogg',
];

type SortKey = 'modified' | 'name' | 'duration';
type ViewMode = 'grid' | 'list';
const LS_VIEW = 'flickline.home.view';

function readView(): ViewMode {
  try {
    return localStorage.getItem(LS_VIEW) === 'list' ? 'list' : 'grid';
  } catch {
    return 'grid';
  }
}

function formatRelative(ms: number): string {
  const diff = Date.now() - ms;
  const mins = Math.floor(diff / 60_000);
  if (mins < 1) return t('Just now');
  if (mins < 60) return t('{mins} min ago', { mins });
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return t('{n} h ago', { n: hrs });
  const days = Math.floor(hrs / 24);
  if (days === 1) return t('Yesterday');
  if (days < 7) return t('{days} days ago', { days });
  return new Date(ms).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
}

function Cover(props: { p: ProjectMeta }): JSX.Element {
  const [failed, setFailed] = createSignal(false);
  const src = (): string | null => (failed() ? null : api().projectCoverUrl(props.p));
  return (
    <Show
      when={src()}
      fallback={
        <span class="cover-empty" aria-hidden="true">
          <Icon name="Film" size={20} />
        </span>
      }
    >
      {(s) => <img src={s()} alt="" loading="lazy" draggable={false} onError={() => setFailed(true)} />}
    </Show>
  );
}

export function HomeScreen(): JSX.Element {
  const [list, { refetch }] = createResource(() => api().listProjects());
  const [query, setQuery] = createSignal('');
  const [sort, setSort] = createSignal<SortKey>('modified');
  const [viewMode, setViewModeSignal] = createSignal<ViewMode>(readView());
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);

  const setViewMode = (v: ViewMode): void => {
    setViewModeSignal(v);
    try {
      localStorage.setItem(LS_VIEW, v);
    } catch {
      /* storage unavailable */
    }
  };

  const importAndStart = async (): Promise<void> => {
    try {
      const picked = await api().pickFile(t('Choose media to start a project'), MEDIA_EXTS);
      if (!picked) return;
      const projName = baseName(picked).replace(/\.[^.]+$/, '') || t('New project');
      const p = await api().createProject(projName);
      await openProject(p.id);
      const assets = await importMedia([picked]);
      if (assets.length) await addMedia(assets);
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const shown = (): ProjectMeta[] => {
    const q = query().trim().toLowerCase();
    const l = (list() ?? []).filter((p) => p.name.toLowerCase().includes(q));
    if (sort() === 'name') return [...l].sort((a, b) => a.name.localeCompare(b.name));
    if (sort() === 'duration') return [...l].sort((a, b) => b.duration - a.duration);
    return [...l].sort((a, b) => b.modifiedMs - a.modifiedMs);
  };

  const total = (): number => (list() ?? []).length;

  /** Runs a project operation, reports failures and refreshes the list. */
  const act = async (f: () => Promise<unknown>): Promise<void> => {
    try {
      await f();
    } catch (e) {
      toast(String(e), 'error');
    }
    await refetch();
  };

  const trashMenu = async (e: MouseEvent): Promise<void> => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const items = await api().listTrash();
    setMenu({
      x: r.left,
      y: r.bottom + 4,
      items: items.length
        ? [
            ...items.map((x) => ({
              label: t('Restore “{name}”  ·  deleted {deletedMs}', {
                name: x.meta.name,
                deletedMs: formatRelative(x.deletedMs),
              }),
              action: () =>
                void act(async () => {
                  await api().restoreProject(x.key);
                  toast(t('Restored “{name}”', { name: x.meta.name }));
                }),
            })),
            { separator: true },
            {
              label: t('Empty trash…'),
              action: () =>
                void askConfirm(
                  t('Empty trash'),
                  t('Permanently delete {n} projects? This cannot be undone.', { n: items.length }),
                  { ok: t('Delete permanently'), danger: true },
                ).then((yes) => {
                  if (yes) void act(() => api().emptyTrash());
                }),
            },
          ]
        : [{ label: t('The trash is empty'), disabled: true }],
    });
  };

  const projectMenu = (x: number, y: number, p: ProjectMeta): void => {
    setMenu({
      x,
      y,
      items: [
        { label: t('Open'), action: () => void openProject(p.id) },
        {
          label: t('Rename'),
          action: () =>
            void askText(t('Rename project'), p.name).then((name) => {
              if (name?.trim()) void act(() => api().renameProject(p.id, name.trim()));
            }),
        },
        { label: t('Duplicate'), action: () => void act(() => api().duplicateProject(p.id)) },
        { label: t('Earlier states…'), action: () => setBackups(p) },
        {
          label: t('Save as template…'),
          action: () =>
            void askText(t('Save as template'), p.name, { label: t('Name'), ok: t('Save') }).then((name) => {
              if (name?.trim())
                void act(async () => {
                  await api().saveTemplate(p.id, name.trim());
                  toast(t('“{trim}” is now under New project', { trim: name.trim() }));
                });
            }),
        },
        { separator: true },
        {
          label: t('Delete'),
          action: () =>
            void askConfirm(
              t('Delete project'),
              t('Move "{name}" to the trash? You can restore it for 30 days. Your media files are not touched.', {
                name: p.name,
              }),
              { ok: t('Move to trash'), danger: true },
            ).then((yes) => {
              if (yes) void act(() => api().deleteProject(p.id));
            }),
        },
      ],
    });
  };

  const onContext = (e: MouseEvent, p: ProjectMeta): void => {
    e.preventDefault();
    projectMenu(e.clientX, e.clientY, p);
  };

  const onMore = (e: MouseEvent, p: ProjectMeta): void => {
    e.stopPropagation();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    projectMenu(r.left, r.bottom + 4, p);
  };

  const [backups, setBackups] = createSignal<ProjectMeta | null>(null);

  const startFrom = async (tpl: ProjectMeta): Promise<void> => {
    try {
      const name = freeName((await api().listProjects()).map((p) => p.name));
      await openProject(await api().projectFromTemplate(tpl.id, name));
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const openPackage = async (): Promise<void> => {
    const path = await api().pickFile(t('Open package'), ['zip']);
    if (!path) return;
    jobStarted('openPackage', 'openPackage');
    try {
      await openProject(await api().openPackage(path));
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      jobEnded('openPackage');
    }
  };
  const [transfer, setTransfer] = createSignal<{ id: string; notes: string[] } | null>(null);
  const openTimeline = async (): Promise<void> => {
    const path = await api().pickFile(t('Open timeline'), ['otio']);
    if (!path) return;
    try {
      const made = await api().importTimeline(path);
      if (made.notes.length) setTransfer(made);
      else await openProject(made.id);
    } catch (e) {
      toast(String(e), 'error');
    }
  };
  const openPackageFolder = async (): Promise<void> => {
    const path = await api().pickFolder(t('Open package folder'));
    if (!path) return;
    try {
      await openProject(await api().openPackage(path));
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  const presetMenu = async (e: MouseEvent): Promise<void> => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const templates = await api()
      .listTemplates()
      .catch((): ProjectMeta[] => []);
    setMenu({
      x: r.right - 220,
      y: r.bottom + 4,
      items: [
        ...CANVAS_PRESETS.map((c) => ({
          label: `${c.label}  ·  ${ltr(c.detail)}`,
          action: () => void newProject({ width: c.width, height: c.height, aspect: c.aspect }),
        })),
        ...(templates.length
          ? [
              { separator: true },
              ...templates.map((x) => ({
                label: t('From “{name}”', { name: x.name }),
                action: () => void startFrom(x),
              })),
              {
                label: t('Delete template'),
                submenu: templates.map((x) => ({
                  label: x.name,
                  action: () =>
                    void askConfirm(t('Delete template'), t('Delete the template “{name}”?', { name: x.name }), {
                      ok: t('Delete'),
                      danger: true,
                    }).then((yes) => {
                      if (yes) void act(() => api().deleteTemplate(x.id));
                    }),
                })),
              },
            ]
          : []),
        { separator: true },
        { label: t('Open package (zip)…'), action: () => void openPackage() },
        { label: t('Open package (folder)…'), action: () => void openPackageFolder() },
        { label: t('Open timeline (OpenTimelineIO)…'), action: () => void openTimeline() },
      ],
    });
  };

  const keyOpen = (e: KeyboardEvent, p: ProjectMeta): void => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      void openProject(p.id);
    }
  };

  return (
    <div class="home">
      <TopBar home />
      <main class="home-body">
        <div class="home-inner">
          <header class="home-toolbar">
            <div class="home-title">
              <h1>{t('Projects')}</h1>
              <Show when={total() > 0}>
                <span class="home-count">{total()}</span>
              </Show>
            </div>
            <div class="home-actions">
              <Show when={total() > 0}>
                <label class="home-search">
                  <Icon name="Search" size={14} />
                  <input
                    placeholder={t('Search')}
                    aria-label={t('Search projects')}
                    value={query()}
                    onInput={(e) => setQuery(e.currentTarget.value)}
                  />
                </label>
                <select
                  class="field"
                  aria-label={t('Sort projects')}
                  value={sort()}
                  onChange={(e) => setSort(e.currentTarget.value as SortKey)}
                >
                  <option value="modified">{t('Last modified')}</option>
                  <option value="name">{t('Name')}</option>
                  <option value="duration">{t('Duration')}</option>
                </select>
                <div class="seg" role="group" aria-label={t('View')}>
                  <button
                    classList={{ on: viewMode() === 'grid' }}
                    aria-label={t('Grid view')}
                    title={t('Grid view')}
                    onClick={() => setViewMode('grid')}
                  >
                    <Icon name="LayoutGrid" size={14} />
                  </button>
                  <button
                    classList={{ on: viewMode() === 'list' }}
                    aria-label={t('List view')}
                    title={t('List view')}
                    onClick={() => setViewMode('list')}
                  >
                    <Icon name="List" size={14} />
                  </button>
                </div>
                <span class="home-sep" />
              </Show>
              <button class="icon-btn" title={t('Trash')} aria-label={t('Trash')} onClick={(e) => void trashMenu(e)}>
                <Icon name="Trash2" size={15} />
              </button>
              <button class="btn" onClick={() => void importAndStart()}>
                <Icon name="FolderInput" size={14} /> {t('Import media')}
              </button>
              <div class="split-btn">
                <button class="btn primary" onClick={() => void newProject()} title={t('New project (Ctrl+N)')}>
                  <Icon name="Plus" size={14} /> {t('Create project')}
                </button>
                <button
                  class="btn primary caret"
                  aria-label={t('New project with canvas preset')}
                  onClick={(e) => void presetMenu(e)}
                >
                  <Icon name="ChevronDown" size={14} />
                </button>
              </div>
            </div>
          </header>

          <Show
            when={shown().length}
            fallback={
              <div class="home-empty">
                <Show
                  when={query()}
                  fallback={
                    <>
                      <span class="ic">
                        <Icon name="Clapperboard" size={22} />
                      </span>
                      <b>{t('No projects yet')}</b>
                      <span class="muted">
                        {t('Create a project, or drop video, audio and image files into this window.')}
                      </span>
                      <span class="home-first">
                        <button class="btn primary" onClick={() => void newProject()}>
                          <Icon name="Plus" size={14} /> {t('New project')}
                        </button>
                        <button class="btn" onClick={() => void openTutorial()}>
                          <Icon name="GraduationCap" size={14} /> {t('Open the tutorial')}
                        </button>
                      </span>
                    </>
                  }
                >
                  <b>{t('No projects match “{query}”', { query: query() })}</b>
                </Show>
              </div>
            }
          >
            <Show
              when={viewMode() === 'list'}
              fallback={
                <div class="proj-grid">
                  <For each={shown()}>
                    {(p) => (
                      <div
                        class="proj-card"
                        role="button"
                        tabIndex={0}
                        onClick={() => void openProject(p.id)}
                        onKeyDown={(e) => keyOpen(e, p)}
                        onContextMenu={(e) => onContext(e, p)}
                      >
                        <div class="cover">
                          <Cover p={p} />
                          <span class="dur mono">{formatShort(p.duration)}</span>
                        </div>
                        <div class="card-foot">
                          <div class="card-text">
                            <div class="title" title={p.name}>
                              {p.name}
                            </div>
                            <div class="sub" title={new Date(p.modifiedMs).toLocaleString()}>
                              {formatRelative(p.modifiedMs)}
                            </div>
                          </div>
                          <button class="icon-btn more" aria-label={t('Project actions')} onClick={(e) => onMore(e, p)}>
                            <Icon name="Ellipsis" size={15} />
                          </button>
                        </div>
                      </div>
                    )}
                  </For>
                </div>
              }
            >
              <div class="proj-list" role="table">
                <div class="proj-row head" role="row">
                  <span />
                  <span>{t('Name')}</span>
                  <span>{t('Modified')}</span>
                  <span>{t('Duration')}</span>
                  <span>{t('Clips')}</span>
                  <span />
                </div>
                <For each={shown()}>
                  {(p) => (
                    <div
                      class="proj-row"
                      role="row"
                      tabIndex={0}
                      onClick={() => void openProject(p.id)}
                      onKeyDown={(e) => keyOpen(e, p)}
                      onContextMenu={(e) => onContext(e, p)}
                    >
                      <span class="thumb">
                        <Cover p={p} />
                      </span>
                      <span class="name" title={p.name}>
                        {p.name}
                      </span>
                      <span class="muted" title={new Date(p.modifiedMs).toLocaleString()}>
                        {formatRelative(p.modifiedMs)}
                      </span>
                      <span class="mono muted">{formatShort(p.duration)}</span>
                      <span class="muted">{p.clipCount}</span>
                      <button class="icon-btn more" aria-label={t('Project actions')} onClick={(e) => onMore(e, p)}>
                        <Icon name="Ellipsis" size={15} />
                      </button>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </Show>
        </div>
      </main>
      <Show when={transfer()}>
        {(x) => (
          <TransferNotes
            title={t('Open timeline')}
            intro={t('The timeline is now a project.')}
            notes={x().notes}
            onClose={() => {
              const id = x().id;
              setTransfer(null);
              void openProject(id);
            }}
          />
        )}
      </Show>
      <Show when={backups()}>
        {(p) => <BackupsDialog project={p()} onClose={() => setBackups(null)} onOpen={(id) => void openProject(id)} />}
      </Show>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
