import { For, Show, createResource, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { TopBar } from '../../app/TopBar';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { api } from '../../core/ipc';
import type { ProjectMeta } from '../../core/ipc/model';
import { newProject, openProject } from '../../app/App';
import { addMedia } from '../../core/actions';
import { toast } from '../../core/store/ui';
import { formatShort } from '../../core/time';
import { t } from '../../core/i18n';
import { askConfirm, askText } from '../../components/Prompt';

export function HomeScreen(): JSX.Element {
  const [list, { refetch }] = createResource(() => api().listProjects());
  const [query, setQuery] = createSignal('');
  const [sort, setSort] = createSignal<'modified' | 'name'>('modified');
  const [dragOver, setDragOver] = createSignal(false);
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);

  const createFromDropped = async (files: File[] | string[]): Promise<void> => {
    const first = files[0];
    if (!first) return;
    const rawName = typeof first === 'string' ? (first.split('/').pop() ?? 'New project') : first.name;
    const projName = rawName.replace(/\.[^.]+$/, '') || 'New project';
    try {
      const p = await api().createProject(projName);
      await openProject(p.id);
      const assets = await api().importFiles(files);
      for (const a of assets) await addMedia(a);
    } catch (e) {
      toast(String(e), 'error');
    }
  };

  onMount(() => {
    const un = api().onFileDrop((ev) => {
      if (ev.kind === 'enter') setDragOver(true);
      else if (ev.kind === 'leave') setDragOver(false);
      else if (ev.kind === 'drop') {
        setDragOver(false);
        void createFromDropped(ev.paths);
      }
    });
    onCleanup(un);
  });
  const shown = (): ProjectMeta[] => {
    const q = query().toLowerCase();
    const l = (list() ?? []).filter((p) => p.name.toLowerCase().includes(q));
    return sort() === 'name' ? [...l].sort((a, b) => a.name.localeCompare(b.name)) : l;
  };
  const context = (e: MouseEvent, p: ProjectMeta): void => {
    e.preventDefault();
    setMenu({
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: 'Open', action: () => void openProject(p.id) },
        {
          label: t('rename'),
          action: () =>
            void askText('Rename project', p.name, { ok: 'Rename' }).then((name) => {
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
  return (
    <div
      class={`home ${dragOver() ? 'drop-active' : ''}`}
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDragOver(false);
        const files = Array.from(e.dataTransfer?.files ?? []);
        if (files.length) void createFromDropped(files);
      }}
    >
      <TopBar home />
      <div class="home-body">
        <div class="home-hero">
          <button class="create-tile" onClick={() => void newProject()}>
            <span class="plus">
              <Icon name="Plus" size={22} />
            </span>
            {t('home.create')}
          </button>
        </div>
        <div style={{ display: 'flex', 'align-items': 'center', gap: '12px', 'margin-bottom': '14px' }}>
          <h3 style={{ margin: 0 }}>{t('home.projects')}</h3>
          <input
            class="field"
            placeholder={t('search')}
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            style={{ width: '220px', 'margin-left': 'auto' }}
          />
          <select class="field" value={sort()} onChange={(e) => setSort(e.currentTarget.value as 'modified' | 'name')}>
            <option value="modified">Last modified</option>
            <option value="name">Name</option>
          </select>
        </div>
        <Show
          when={shown().length}
          fallback={
            <div class="home-empty">
              <span class="ic">
                <Icon name="Clapperboard" size={26} />
              </span>
              <b>{query() ? 'No matching projects' : t('home.empty')}</b>
              <span class="muted">
                {query() ? 'Try a different search.' : 'Create a project, or drop video, audio or image files here.'}
              </span>
            </div>
          }
        >
          <div class="proj-grid">
            <For each={shown()}>
              {(p) => (
                <div class="proj-card" onClick={() => void openProject(p.id)} onContextMenu={(e) => context(e, p)}>
                  <div class="cover">
                    <Show when={p.cover} fallback={<Icon name="Film" size={28} />}>
                      {(c) => <img src={c()} alt="" style={{ width: '100%', height: '100%', 'object-fit': 'cover' }} />}
                    </Show>
                    <span class="dur mono">{formatShort(p.duration)}</span>
                  </div>
                  <div class="title">{p.name}</div>
                  <div class="sub">
                    {new Date(p.modifiedMs).toLocaleString()} · {p.clipCount} clips
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
      <Show when={menu()}>{(m) => <Menu x={m().x} y={m().y} items={m().items} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
