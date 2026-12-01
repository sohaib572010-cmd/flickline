import { For, Show, createResource, createSignal, type JSX } from 'solid-js';
import { TopBar } from '../../app/TopBar';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { AspectPreset, ProjectMeta } from '../../core/ipc/model';
import { newProject, openProject } from '../../app/App';
import { addMedia, importMedia } from '../../core/actions';
import { toast } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { baseName } from '../../core/util';
import { t } from '../../core/i18n';
import { askConfirm, askText } from '../../components/Prompt';

interface CanvasPreset {
  label: string;
  detail: string;
  width: number;
  height: number;
  aspect: AspectPreset;
}

const CANVAS_PRESETS: CanvasPreset[] = [
  { label: '16:9 Landscape', detail: '1920 × 1080', width: 1920, height: 1080, aspect: '16:9' },
  { label: '16:9 Landscape 4K', detail: '3840 × 2160', width: 3840, height: 2160, aspect: '16:9' },
  { label: '9:16 Portrait', detail: '1080 × 1920', width: 1080, height: 1920, aspect: '9:16' },
  { label: '1:1 Square', detail: '1080 × 1080', width: 1080, height: 1080, aspect: '1:1' },
  { label: '4:3 Standard', detail: '1440 × 1080', width: 1440, height: 1080, aspect: '4:3' },
  { label: '21:9 Cinema', detail: '2560 × 1080', width: 2560, height: 1080, aspect: '21:9' },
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
  if (mins < 1) return 'Just now';
  if (mins < 60) return `${mins} min ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs} h ago`;
  const days = Math.floor(hrs / 24);
  if (days === 1) return 'Yesterday';
  if (days < 7) return `${days} days ago`;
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
      const picked = await api().pickFile('Choose media to start a project', MEDIA_EXTS);
      if (!picked) return;
      const projName = baseName(picked).replace(/\.[^.]+$/, '') || 'New project';
      const p = await api().createProject(projName);
      await openProject(p.id);
      const assets = await importMedia([picked]);
      for (const a of assets) await addMedia(a);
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

  const projectMenu = (x: number, y: number, p: ProjectMeta): void => {
    setMenu({
      x,
      y,
      items: [
        { label: 'Open', action: () => void openProject(p.id) },
        {
          label: t('rename'),
          action: () =>
            void askText('Rename project', p.name).then((name) => {
              if (name?.trim()) void api().renameProject(p.id, name.trim()).then(refetch);
            }),
        },
        { label: t('duplicate'), action: () => void api().duplicateProject(p.id).then(refetch) },
        { separator: true },
        {
          label: t('delete'),
          action: () =>
            void askConfirm('Delete project', `Delete "${p.name}"? This cannot be undone.`, {
              ok: 'Delete',
              danger: true,
            }).then((yes) => {
              if (yes) void api().deleteProject(p.id).then(refetch);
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

  const presetMenu = (e: MouseEvent): void => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.right - 220,
      y: r.bottom + 4,
      items: CANVAS_PRESETS.map((c) => ({
        label: `${c.label}  ·  ${c.detail}`,
        action: () => void newProject({ width: c.width, height: c.height, aspect: c.aspect }),
      })),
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
              <h1>{t('home.projects')}</h1>
              <Show when={total() > 0}>
                <span class="home-count">{total()}</span>
              </Show>
            </div>
            <div class="home-actions">
              <Show when={total() > 0}>
                <label class="home-search">
                  <Icon name="Search" size={14} />
                  <input
                    placeholder={t('search')}
                    aria-label="Search projects"
                    value={query()}
                    onInput={(e) => setQuery(e.currentTarget.value)}
                  />
                </label>
                <select
                  class="field"
                  aria-label="Sort projects"
                  value={sort()}
                  onChange={(e) => setSort(e.currentTarget.value as SortKey)}
                >
                  <option value="modified">Last modified</option>
                  <option value="name">Name</option>
                  <option value="duration">Duration</option>
                </select>
                <div class="seg" role="group" aria-label="View">
                  <button
                    classList={{ on: viewMode() === 'grid' }}
                    aria-label="Grid view"
                    title="Grid view"
                    onClick={() => setViewMode('grid')}
                  >
                    <Icon name="LayoutGrid" size={14} />
                  </button>
                  <button
                    classList={{ on: viewMode() === 'list' }}
                    aria-label="List view"
                    title="List view"
                    onClick={() => setViewMode('list')}
                  >
                    <Icon name="List" size={14} />
                  </button>
                </div>
                <span class="home-sep" />
              </Show>
              <button class="btn" onClick={() => void importAndStart()}>
                <Icon name="FolderInput" size={14} /> Import media
              </button>
              <div class="split-btn">
                <button class="btn primary" onClick={() => void newProject()} title="New project (Ctrl+N)">
                  <Icon name="Plus" size={14} /> {t('home.create')}
                </button>
                <button class="btn primary caret" aria-label="New project with canvas preset" onClick={presetMenu}>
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
                      <b>{t('home.empty')}</b>
                      <span class="muted">
                        Create a project, or drop video, audio and image files into this window.
                      </span>
                    </>
                  }
                >
                  <b>No projects match “{query()}”</b>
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
                          <button class="icon-btn more" aria-label="Project actions" onClick={(e) => onMore(e, p)}>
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
                  <span>Name</span>
                  <span>Modified</span>
                  <span>Duration</span>
                  <span>Clips</span>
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
                      <button class="icon-btn more" aria-label="Project actions" onClick={(e) => onMore(e, p)}>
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
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
