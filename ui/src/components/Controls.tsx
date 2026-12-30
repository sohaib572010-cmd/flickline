import { For, Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { Icon } from './Icon';
import { rtl, t } from '../core/i18n';
import { useRowLabel } from './rowLabel';

export function Toggle(props: { value: boolean; onChange: (v: boolean) => void; 'aria-label'?: string }): JSX.Element {
  const row = useRowLabel();
  return (
    <button
      class={`toggle ${props.value ? 'on' : ''}`}
      role="switch"
      aria-checked={props.value}
      aria-label={props['aria-label'] ?? row()}
      onClick={() => props.onChange(!props.value)}
    />
  );
}

export function Checkbox(props: { value: boolean; onChange: (v: boolean) => void; label?: string }): JSX.Element {
  return (
    <button
      style={{ display: 'inline-flex', 'align-items': 'center', gap: '8px' }}
      role="checkbox"
      aria-checked={props.value}
      onClick={() => props.onChange(!props.value)}
    >
      <span class={`checkbox ${props.value ? 'on' : ''}`}>{props.value && <Icon name="Check" size={11} />}</span>
      {props.label}
    </button>
  );
}

export interface TabDef {
  id: string;
  label: string;
}

export function Tabs(props: {
  tabs: TabDef[];
  value: string;
  onChange: (id: string) => void;
  variant?: 'underline' | 'segment';
}): JSX.Element {
  return (
    <div class={`tabs ${props.variant ?? 'underline'}`} role="tablist">
      <For each={props.tabs}>
        {(t) => (
          <button role="tab" aria-selected={props.value === t.id} onClick={() => props.onChange(t.id)}>
            {t.label}
          </button>
        )}
      </For>
    </div>
  );
}

export function Select<T extends string | number>(props: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  mixed?: boolean;
  width?: number;
  'aria-label'?: string;
}): JSX.Element {
  const row = useRowLabel();
  return (
    <span class="select" style={props.width ? { width: `${props.width}px` } : undefined}>
      <select
        aria-label={props['aria-label'] ?? row()}
        style={props.width ? { width: `${props.width}px` } : undefined}
        value={props.mixed ? '' : String(props.value)}
        onChange={(e) => {
          const raw = e.currentTarget.value;
          const opt = props.options.find((o) => String(o.value) === raw);
          if (opt) props.onChange(opt.value);
        }}
      >
        <Show when={props.mixed}>
          <option value="" disabled>
            {t('Mixed')}
          </option>
        </Show>
        <For each={props.options}>{(o) => <option value={String(o.value)}>{o.label}</option>}</For>
      </select>
    </span>
  );
}

export interface MenuItem {
  label?: string;
  shortcut?: string;
  disabled?: boolean;
  checked?: boolean;
  separator?: boolean;
  submenu?: MenuItem[];
  action?: () => void;
}

let menuSeq = 0;

/**
 * Popup menu at a screen position; closes on outside click / Esc.
 * Submenus share the root's `tree` id, so a click inside any menu of the
 * same tree never counts as an "outside" click (which used to close the
 * whole tree on mousedown and swallow every submenu item's click).
 * Keyboard: Up/Down move, Right/Enter open a submenu, Left closes it,
 * Enter/Space activate.
 */
export function Menu(props: {
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
  /** Internal: shared id of the menu tree (set for submenus). */
  tree?: string;
  /** Internal: closes only this submenu level (Left arrow). */
  onBack?: () => void;
}): JSX.Element {
  let el!: HTMLDivElement;
  // The tree id and root-ness are fixed for the menu's lifetime.
  // eslint-disable-next-line solid/reactivity
  const isRoot = props.tree === undefined;
  // eslint-disable-next-line solid/reactivity
  const tree = props.tree ?? `m${++menuSeq}`;
  const [sub, setSub] = createSignal<{ idx: number; x: number; y: number } | null>(null);
  const [focus, setFocus] = createSignal(-1);
  const enabled = (i: number): boolean => {
    const it = props.items[i];
    return !!it && !it.separator && !it.disabled;
  };
  const move = (dir: 1 | -1): void => {
    const n = props.items.length;
    let i = focus();
    for (let k = 0; k < n; k++) {
      i = (i + dir + n) % n;
      if (enabled(i)) {
        setFocus(i);
        (el.querySelectorAll('button.item')[itemIndex(i)] as HTMLElement | undefined)?.focus();
        return;
      }
    }
  };
  // Index among rendered buttons (separators render as divs).
  const itemIndex = (i: number): number => props.items.slice(0, i).filter((it) => !it.separator).length;
  const openSub = (i: number): void => {
    const btn = el.querySelectorAll('button.item')[itemIndex(i)] as HTMLElement | undefined;
    if (!btn) return;
    const r = btn.getBoundingClientRect();
    setSub({ idx: i, x: rtl ? r.left - 2 : r.right + 2, y: r.top - 4 });
  };
  const activate = (i: number): void => {
    const it = props.items[i];
    if (!it || it.disabled || it.separator) return;
    if (it.submenu) {
      openSub(i);
      return;
    }
    // Close first so actions that open dialogs/menus are not torn down.
    props.onClose();
    it.action?.();
  };
  const onDoc = (e: MouseEvent): void => {
    const t = e.target as Element | null;
    if (t?.closest?.(`[data-menu-tree="${tree}"]`)) return;
    props.onClose();
  };
  const onKey = (e: KeyboardEvent): void => {
    // Only the deepest open level handles keys.
    if (sub()) return;
    const handled = (): void => {
      e.preventDefault();
      e.stopPropagation();
    };
    switch (e.key) {
      case 'Escape':
        handled();
        if (props.onBack) props.onBack();
        else props.onClose();
        break;
      case 'ArrowDown':
        handled();
        move(1);
        break;
      case 'ArrowUp':
        handled();
        move(-1);
        break;
      case rtl ? 'ArrowLeft' : 'ArrowRight':
        if (focus() >= 0 && props.items[focus()]?.submenu) {
          handled();
          openSub(focus());
        }
        break;
      case rtl ? 'ArrowRight' : 'ArrowLeft':
        if (props.onBack) {
          handled();
          props.onBack();
        }
        break;
      case 'Enter':
      case ' ':
        if (focus() >= 0) {
          handled();
          activate(focus());
        }
        break;
    }
  };
  onMount(() => {
    if (isRoot) setTimeout(() => document.addEventListener('mousedown', onDoc, true), 0);
    window.addEventListener('keydown', onKey, true);
    const r = el.getBoundingClientRect();
    if (r.bottom > window.innerHeight) el.style.top = `${Math.max(4, window.innerHeight - r.height - 4)}px`;
    if (rtl && props.tree) {
      // Submenus open towards the left, or on the other side without room there.
      const left = props.x - r.width;
      el.style.left = `${left >= 4 ? left : Math.min(props.x + 184, window.innerWidth - r.width - 4)}px`;
    } else if (r.right > window.innerWidth) {
      // Submenus flip to the left of their parent when there is no room.
      const left = props.tree ? props.x - r.width - 4 - 180 : window.innerWidth - r.width - 4;
      el.style.left = `${Math.max(4, left)}px`;
    }
    if (props.tree) move(1);
  });
  onCleanup(() => {
    document.removeEventListener('mousedown', onDoc, true);
    window.removeEventListener('keydown', onKey, true);
  });
  return (
    <Portal>
      <div
        ref={el}
        class="menu"
        role="menu"
        data-menu-tree={tree}
        style={{ left: `${props.x}px`, top: `${props.y}px` }}
        onContextMenu={(e) => e.preventDefault()}
      >
        <For each={props.items}>
          {(it, i) =>
            it.separator ? (
              <div class="sep" />
            ) : (
              <button
                class={`item ${sub()?.idx === i() ? 'active' : ''}`}
                role="menuitem"
                aria-haspopup={it.submenu ? 'menu' : undefined}
                disabled={it.disabled}
                onMouseEnter={() => {
                  setFocus(i());
                  if (it.submenu) openSub(i());
                  else setSub(null);
                }}
                onClick={() => activate(i())}
              >
                <span style={{ width: '14px', display: 'inline-flex' }}>
                  {it.checked && <Icon name="Check" size={13} />}
                </span>
                {it.label}
                <Show when={it.submenu} fallback={<span class="kbd">{it.shortcut}</span>}>
                  <span class="chev">
                    <Icon name="ChevronRight" size={13} class="flip" />
                  </span>
                </Show>
              </button>
            )
          }
        </For>
      </div>
      <Show when={sub()}>
        {(s) => (
          <Menu
            x={s().x}
            y={s().y}
            items={props.items[s().idx]?.submenu ?? []}
            onClose={props.onClose}
            onBack={() => {
              const idx = s().idx;
              setSub(null);
              setFocus(idx);
              (el.querySelectorAll('button.item')[itemIndex(idx)] as HTMLElement | undefined)?.focus();
            }}
            tree={tree}
          />
        )}
      </Show>
    </Portal>
  );
}

const FOCUSABLE =
  'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex="0"]';

/** Keeps the focus inside an open dialog and gives it back afterwards. */
export function holdFocus(el: HTMLElement): void {
  const before = document.activeElement as HTMLElement | null;
  const inside = (): HTMLElement[] =>
    [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.getClientRects().length > 0);
  if (!el.contains(document.activeElement)) {
    const list = inside();
    // Not the cross in the corner, if there is anything else.
    (list.find((x) => !x.classList.contains('close')) ?? list[0] ?? el).focus({ preventScroll: true });
  }
  const onKey = (e: KeyboardEvent): void => {
    if (e.key !== 'Tab') return;
    const list = inside();
    const [first, last] = [list[0], list[list.length - 1]];
    const at = document.activeElement;
    if (!first || !last) return;
    if (e.shiftKey ? at === first || !el.contains(at) : at === last || !el.contains(at)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
    }
  };
  el.addEventListener('keydown', onKey);
  onCleanup(() => {
    el.removeEventListener('keydown', onKey);
    if (before?.isConnected && (document.activeElement === document.body || el.contains(document.activeElement)))
      before.focus({ preventScroll: true });
  });
}

export function Dialog(props: {
  title: string;
  onClose: () => void;
  width?: number;
  children: JSX.Element;
  footer?: JSX.Element;
}): JSX.Element {
  let el!: HTMLDivElement;
  onMount(() => holdFocus(el));
  return (
    <Portal>
      <div class="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
        <div
          class="dialog"
          ref={el}
          tabIndex={-1}
          role="dialog"
          aria-modal="true"
          aria-label={props.title}
          style={{ width: `${props.width ?? 560}px` }}
        >
          <header>
            {props.title}
            <button class="icon-btn close" aria-label={t('Close')} onClick={() => props.onClose()}>
              <Icon name="X" />
            </button>
          </header>
          <div class="body">{props.children}</div>
          <Show when={props.footer}>
            <footer>{props.footer}</footer>
          </Show>
        </div>
      </div>
    </Portal>
  );
}

export function Section(props: {
  title: string;
  enabled?: boolean;
  onToggle?: (v: boolean) => void;
  tools?: JSX.Element;
  children: JSX.Element;
  open?: boolean;
}): JSX.Element {
  // `open` is only the initial state; the user toggles it afterwards.
  // eslint-disable-next-line solid/reactivity
  const [open, setOpen] = createSignal(props.open ?? true);
  return (
    <div class="section">
      <div class="shead">
        <Show when={props.onToggle}>
          <button
            class={`checkbox ${props.enabled ? 'on' : ''}`}
            role="checkbox"
            aria-checked={!!props.enabled}
            aria-label={t('Enable {title}', { title: props.title })}
            onClick={() => props.onToggle?.(!props.enabled)}
          >
            {props.enabled && <Icon name="Check" size={11} />}
          </button>
        </Show>
        <button
          style={{ display: 'inline-flex', 'align-items': 'center', gap: '4px', 'font-weight': 600 }}
          aria-expanded={open()}
          onClick={() => setOpen(!open())}
        >
          {props.title}
          <span class={`caret ${open() ? '' : 'closed'}`}>
            <Icon name="ChevronDown" size={13} />
          </span>
        </button>
        <div class="tools">{props.tools}</div>
      </div>
      <Show when={open()}>{props.children}</Show>
    </div>
  );
}
