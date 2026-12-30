import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Dialog, Select } from '../../components/Controls';
import { allCommands, contextOf, keymap, overrides, setKeymapOverrides } from '../../core/commands/registry';
import { KEYMAP_PRESETS, chordOf, findConflicts } from '../../core/commands/keymap';
import { t } from '../../core/i18n';
import { api } from '../../core/ipc';

export function ShortcutsDialog(props: { onClose: () => void }): JSX.Element {
  const [q, setQ] = createSignal('');
  const [recording, setRecording] = createSignal<string | null>(null);
  const conflicts = createMemo(() => findConflicts(keymap(), contextOf));
  const conflictOf = (id: string): string | undefined => {
    const c = conflicts().find((x) => x.commands.includes(id));
    return c ? t('Conflicts with {id} ({chord})', { id: c.commands.find((x) => x !== id), chord: c.chord }) : undefined;
  };
  const save = (o: Record<string, string[]>): void => {
    setKeymapOverrides(o);
    void api().setKeymap(o);
  };
  const onKey = (e: KeyboardEvent): void => {
    const id = recording();
    if (!id) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') return void setRecording(null);
    const chord = chordOf(e);
    if (!chord) return;
    save({ ...overrides(), [id]: e.key === 'Backspace' && !e.ctrlKey ? [] : [chord] });
    setRecording(null);
  };
  onMount(() => window.addEventListener('keydown', onKey, true));
  onCleanup(() => window.removeEventListener('keydown', onKey, true));
  const cats = createMemo(() => [...new Set(allCommands().map((c) => c.category))]);
  return (
    <Dialog
      title={t('Shortcuts')}
      width={680}
      onClose={props.onClose}
      footer={
        <>
          <Select
            aria-label={t('Set of shortcuts')}
            value="Flickline default"
            options={Object.keys(KEYMAP_PRESETS).map((k) => ({ value: k, label: k }))}
            onChange={(k) => save({ ...(KEYMAP_PRESETS[k] ?? {}) })}
          />
          <button class="btn" onClick={() => save({})}>
            {t('Reset all')}
          </button>
          <button class="btn primary" onClick={props.onClose}>
            {t('Done')}
          </button>
        </>
      }
    >
      <input
        class="field"
        placeholder={t('Search commands')}
        style={{ width: '100%', 'margin-bottom': '10px' }}
        value={q()}
        onInput={(e) => setQ(e.currentTarget.value)}
        onKeyDown={(e) => e.stopPropagation()}
      />
      <For each={cats()}>
        {(cat) => (
          <Show
            when={allCommands().some((c) => c.category === cat && c.title.toLowerCase().includes(q().toLowerCase()))}
          >
            <h4 style={{ margin: '12px 0 4px', color: 'var(--text-2)' }}>{cat}</h4>
            <For
              each={allCommands().filter(
                (c) => c.category === cat && c.title.toLowerCase().includes(q().toLowerCase()),
              )}
            >
              {(c) => (
                <div class="kbd-row">
                  <span>
                    {c.title}
                    <Show when={conflictOf(c.id)}>
                      {(m) => (
                        <span class="conflict" title={m()}>
                          {' '}
                          ⚠
                        </span>
                      )}
                    </Show>
                  </span>
                  <span
                    class={`key ${recording() === c.id ? 'rec' : ''}`}
                    onClick={() => setRecording(c.id)}
                    title={t('Click and press a key combination (Backspace clears)')}
                  >
                    {recording() === c.id ? t('Press keys…') : (keymap()[c.id] ?? []).join(', ') || '—'}
                  </span>
                  <span class="muted" style={{ 'font-size': '11px' }}>
                    {contextOf(c.id)}
                  </span>
                </div>
              )}
            </For>
          </Show>
        )}
      </For>
    </Dialog>
  );
}
