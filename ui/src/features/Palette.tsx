// Command palette: every command, and everything that can be put on the
// timeline, found by typing.
import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { Icon, type IconName } from '../components/Icon';
import * as A from '../core/actions';
import { catalog } from '../core/catalog';
import { allCommands, contextOf, runCommand, shortcutLabel } from '../core/commands/registry';
import { score } from '../core/fuzzy';
import { library } from '../core/library';
import { project } from '../core/store/project';
import { applyWorkspace } from '../core/workspaces';
import { t } from '../core/i18n';
import emoji from '../core/emojiNames.json';

interface Entry {
  id: string;
  title: string;
  group: string;
  icon: IconName;
  words?: string;
  shortcut?: string;
  disabled?: boolean;
  run: () => unknown;
}

const SHOWN = 60;
const words = emoji as Record<string, string | undefined>;

/** Things of the library. They need an open project. */
function items(): Entry[] {
  if (!project.open) return [];
  const list = <T extends { id: string; name: string; category: string }>(
    of: readonly T[],
    group: string,
    icon: IconName,
    run: (x: T) => unknown,
  ): Entry[] =>
    of.map((x) => ({ id: `${group}:${x.id}`, title: x.name, group, icon, words: x.category, run: () => run(x) }));
  return [
    ...list(catalog.effects, t('Effect'), 'Sparkles', (x) => A.applyEffect(x.id)),
    ...list(catalog.transitions, t('Transition'), 'ArrowLeftRight', (x) => A.addTransition(x.id)),
    ...list(catalog.filters, t('Filter'), 'SwatchBook', (x) => A.applyFilter(x.id)),
    ...list(
      catalog.stickers.map((s) => ({ ...s, name: `${s.glyph} ${words[s.glyph] ?? s.category}` })),
      t('Sticker'),
      'Sticker',
      (x) => A.addSticker(x.id),
    ),
    ...library.workspaces.map((w): Entry => ({
      id: `workspace:${w.id}`,
      title: w.name,
      group: t('Workspace'),
      icon: 'LayoutDashboard',
      run: () => applyWorkspace(w),
    })),
  ];
}

export function Palette(props: { onClose: () => void }): JSX.Element {
  const [q, setQ] = createSignal('');
  const [at, setAt] = createSignal(0);
  let input!: HTMLInputElement;
  let list!: HTMLDivElement;
  // Commands act on what had the focus.
  const before = document.activeElement as HTMLElement | null;
  const all: Entry[] = [
    ...allCommands()
      .filter((c) => c.id !== 'app.palette')
      .map((c): Entry => ({
        id: c.id,
        title: c.title,
        group: c.category,
        icon: 'Command',
        shortcut: shortcutLabel(c.id),
        disabled: !!c.enabled && !c.enabled(),
        words: contextOf(c.id),
        run: () => runCommand(c.id),
      })),
    ...items(),
  ];
  const found = createMemo((): Entry[] => {
    const query = q().trim();
    if (!query) return all.filter((e) => e.icon === 'Command' && !e.disabled).slice(0, SHOWN);
    return all
      .map((e) => ({ e, s: score(query, e.title, `${e.group} ${e.words ?? ''}`) - (e.disabled ? 50 : 0) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s)
      .slice(0, SHOWN)
      .map((x) => x.e);
  });
  const go = (i: number): void => {
    const n = found().length;
    if (!n) return;
    setAt((i + n) % n);
    list.children[at()]?.scrollIntoView({ block: 'nearest' });
  };
  const choose = (e: Entry | undefined): void => {
    if (!e || e.disabled) return;
    props.onClose();
    before?.focus();
    void e.run();
  };
  onMount(() => {
    input.focus();
    onCleanup(() => before?.isConnected && document.activeElement === document.body && before.focus());
  });
  return (
    <Portal>
      <div class="dialog-backdrop palette-back" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
        <div class="palette" role="dialog" aria-modal="true" aria-label={t('Command palette')}>
          <div class="palette-in">
            <Icon name="Search" size={15} />
            <input
              ref={input}
              value={q()}
              placeholder={t('Type a command, effect, transition, filter or sticker')}
              role="combobox"
              aria-expanded="true"
              aria-controls="palette-list"
              aria-activedescendant={found()[at()] ? `palette-${at()}` : undefined}
              onInput={(e) => {
                setQ(e.currentTarget.value);
                setAt(0);
                list.scrollTop = 0;
              }}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === 'ArrowDown') go(at() + 1);
                else if (e.key === 'ArrowUp') go(at() - 1);
                else if (e.key === 'PageDown') go(Math.min(found().length - 1, at() + 8));
                else if (e.key === 'PageUp') go(Math.max(0, at() - 8));
                else if (e.key === 'Enter') choose(found()[at()]);
                else if (e.key === 'Escape') props.onClose();
                else return;
                e.preventDefault();
              }}
            />
          </div>
          <div class="palette-list" id="palette-list" role="listbox" aria-label={t('Results')} ref={list}>
            <For each={found()}>
              {(e, i) => (
                <div
                  id={`palette-${i()}`}
                  role="option"
                  class="palette-row"
                  classList={{ on: at() === i(), off: !!e.disabled }}
                  aria-selected={at() === i()}
                  aria-disabled={!!e.disabled}
                  onPointerMove={() => setAt(i())}
                  onClick={() => choose(e)}
                >
                  <Icon name={e.icon} size={14} />
                  <span class="name">{e.title}</span>
                  <span class="muted">{e.group}</span>
                  <Show when={e.shortcut}>
                    <kbd>{e.shortcut}</kbd>
                  </Show>
                </div>
              )}
            </For>
          </div>
          <Show when={!found().length}>
            <div class="empty-note muted">{t('Nothing found')}</div>
          </Show>
        </div>
      </div>
    </Portal>
  );
}
