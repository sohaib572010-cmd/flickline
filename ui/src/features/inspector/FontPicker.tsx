// Font picker: every installed and imported family, script filters (Arabic,
// Latin, Cyrillic, CJK, ...), recent and favorite fonts, live previews in the
// font itself, keyboard navigation and a virtualized list (systems often have
// hundreds of families).
import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { Checkbox } from '../../components/Controls';
import { Icon } from '../../components/Icon';
import { PropertyRow } from '../../components/PropertyRow';
import type { FontInfo } from '../../core/ipc/backend';
import { t } from '../../core/i18n';
import {
  SCRIPTS,
  cssFamily,
  favoriteFonts,
  fontCatalog,
  fontsLoaded,
  importFonts,
  loadFonts,
  markRecent,
  recentFonts,
  reloadFonts,
  replaceFont,
  sampleFor,
  toggleFavorite,
} from '../../core/fonts';

const ROW_H = 34;
const HEAD_H = 24;

type Row = { kind: 'head'; label: string } | { kind: 'font'; f: FontInfo };

export function FontPicker(props: {
  value: string | undefined;
  onPick: (family: string) => void;
  /** Shows a family without choosing it; `null` ends that. */
  onPreview?: (family: string | null) => void;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [query, setQuery] = createSignal('');
  const [script, setScript] = createSignal<string | null>(null);
  const [cursor, setCursor] = createSignal(0);
  const [everywhere, setEverywhere] = createSignal(true);
  const [scrollTop, setScrollTop] = createSignal(0);
  const [pos, setPos] = createSignal({ left: 0, top: 0, maxH: 420 });
  let root!: HTMLDivElement;
  let pop: HTMLDivElement | undefined;
  let list: HTMLDivElement | undefined;

  onMount(() => void loadFonts());

  const current = (): string => props.value ?? t('Mixed');
  const byName = createMemo(() => new Map(fontCatalog().map((f) => [f.family, f])));
  const missing = (): boolean => fontsLoaded() && props.value !== undefined && !byName().has(current());

  /** Scripts present in the catalog, in display order. */
  const scripts = createMemo(() => {
    const have = new Set(fontCatalog().flatMap((f) => f.scripts));
    return SCRIPTS.filter((s) => have.has(s.id));
  });

  const matches = (f: FontInfo): boolean => {
    const q = query().trim().toLowerCase();
    const sc = script();
    return (!q || f.family.toLowerCase().includes(q)) && (!sc || f.scripts.includes(sc));
  };

  const rows = createMemo((): Row[] => {
    const all = fontCatalog().filter(matches);
    const out: Row[] = [];
    const filtering = !!query().trim();
    if (!filtering) {
      const fav = favoriteFonts()
        .map((n) => byName().get(n))
        .filter((f): f is FontInfo => !!f && matches(f));
      const rec = recentFonts()
        .map((n) => byName().get(n))
        .filter((f): f is FontInfo => !!f && matches(f) && !favoriteFonts().includes(f.family));
      if (fav.length)
        out.push({ kind: 'head', label: t('Favorites') }, ...fav.map((f) => ({ kind: 'font' as const, f })));
      if (rec.length) out.push({ kind: 'head', label: t('Recent') }, ...rec.map((f) => ({ kind: 'font' as const, f })));
      const imported = all.filter((f) => f.userFile);
      if (imported.length)
        out.push({ kind: 'head', label: t('Imported') }, ...imported.map((f) => ({ kind: 'font' as const, f })));
      const featured = all.filter((f) => f.bundledFile && !f.userFile);
      if (featured.length)
        out.push({ kind: 'head', label: t('Featured') }, ...featured.map((f) => ({ kind: 'font' as const, f })));
      if (out.length) out.push({ kind: 'head', label: t('All fonts') });
    }
    out.push(...all.map((f) => ({ kind: 'font' as const, f })));
    return out;
  });

  const offsets = createMemo(() => {
    const o: number[] = [];
    let y = 0;
    for (const r of rows()) {
      o.push(y);
      y += r.kind === 'head' ? HEAD_H : ROW_H;
    }
    o.push(y);
    return o;
  });
  const fontRows = createMemo(() => rows().flatMap((r, i) => (r.kind === 'font' ? [i] : [])));

  /** Rows inside the scroll viewport (plus overscan). */
  const visible = createMemo(() => {
    const o = offsets();
    const top = scrollTop() - 200;
    const bottom = scrollTop() + pos().maxH + 200;
    const out: { r: Row; i: number; y: number }[] = [];
    rows().forEach((r, i) => {
      const y = o[i] ?? 0;
      if (y + ROW_H >= top && y <= bottom) out.push({ r, i, y });
    });
    return out;
  });

  const place = (): void => {
    const r = root.getBoundingClientRect();
    const width = 300;
    const below = window.innerHeight - r.bottom - 12;
    const above = r.top - 12;
    const maxH = Math.max(220, Math.min(460, Math.max(below, above)));
    const top = below >= 300 || below >= above ? r.bottom + 4 : Math.max(8, r.top - maxH - 4);
    setPos({ left: Math.max(8, Math.min(r.right - width, window.innerWidth - width - 8)), top, maxH });
  };

  const show = (): void => {
    place();
    setOpen(true);
    const idx = rows().findIndex((r) => r.kind === 'font' && r.f.family === current());
    if (idx >= 0) {
      setCursor(idx);
      queueMicrotask(() => scrollTo(idx, true));
    }
  };
  let hover: ReturnType<typeof setTimeout> | undefined;
  /** Waits a moment, so that crossing the list does not load every font. */
  const preview = (family: string | null): void => {
    clearTimeout(hover);
    if (family === null) props.onPreview?.(null);
    else hover = setTimeout(() => props.onPreview?.(family), 90);
  };
  onCleanup(() => preview(null));
  const hide = (): void => {
    preview(null);
    setOpen(false);
    setQuery('');
  };

  const pick = (name: string): void => {
    const lost = missing() ? current() : null;
    const others = lost !== null && everywhere();
    hide();
    if (lost !== null && others) void replaceFont(lost, name);
    else props.onPick(name);
    markRecent(name);
  };

  const scrollTo = (i: number, center = false): void => {
    if (!list) return;
    const y = offsets()[i] ?? 0;
    const h = list.clientHeight;
    if (center) list.scrollTop = Math.max(0, y - h / 2 + ROW_H / 2);
    else if (y < list.scrollTop) list.scrollTop = y;
    else if (y + ROW_H > list.scrollTop + h) list.scrollTop = y + ROW_H - h;
    setScrollTop(list.scrollTop);
  };

  const moveCursor = (dir: 1 | -1): void => {
    const fr = fontRows();
    if (!fr.length) return;
    const at = fr.indexOf(cursor());
    const next = fr[Math.max(0, Math.min(fr.length - 1, at < 0 ? 0 : at + dir))] ?? fr[0] ?? 0;
    setCursor(next);
    scrollTo(next);
    const r = rows()[next];
    if (r?.kind === 'font') preview(r.f.family);
  };

  onMount(() => {
    const onDocDown = (e: MouseEvent): void => {
      const t = e.target as Node;
      if (open() && !root.contains(t) && !pop?.contains(t)) hide();
    };
    const onResize = (): void => {
      if (open()) place();
    };
    document.addEventListener('pointerdown', onDocDown, true);
    window.addEventListener('resize', onResize);
    onCleanup(() => {
      document.removeEventListener('pointerdown', onDocDown, true);
      window.removeEventListener('resize', onResize);
    });
  });

  return (
    <PropertyRow label={t('Font')} inline>
      <div class="font-picker" ref={root}>
        <button
          class="font-trigger"
          classList={{ missing: missing() }}
          type="button"
          onClick={() => (open() ? hide() : show())}
          title={
            missing() ? t('"{current}" is not installed — a fallback font is used', { current: current() }) : current()
          }
        >
          <Show when={missing()}>
            <Icon name="TriangleAlert" size={12} class="warn" />
          </Show>
          <span class="font-trigger-name" style={{ 'font-family': cssFamily(current()) }}>
            {current()}
          </span>
          <Icon name="ChevronDown" size={13} />
        </button>
        <Show when={open()}>
          <Portal>
            <div
              ref={pop}
              class="font-popover"
              style={{ left: `${pos().left}px`, top: `${pos().top}px`, 'max-height': `${pos().maxH}px` }}
            >
              <div class="font-search">
                <Icon name="Search" size={13} />
                <input
                  placeholder={t('Search {n} fonts…', { n: fontCatalog().length })}
                  value={query()}
                  dir="auto"
                  ref={(el) => setTimeout(() => el.focus(), 0)}
                  onInput={(e) => {
                    setQuery(e.currentTarget.value);
                    setCursor(fontRows()[0] ?? 0);
                    if (list) list.scrollTop = 0;
                    setScrollTop(0);
                  }}
                  onKeyDown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Escape') hide();
                    else if (e.key === 'ArrowDown') {
                      e.preventDefault();
                      moveCursor(1);
                    } else if (e.key === 'ArrowUp') {
                      e.preventDefault();
                      moveCursor(-1);
                    } else if (e.key === 'Enter') {
                      const r = rows()[cursor()];
                      const first = rows().find((x): x is Extract<Row, { kind: 'font' }> => x.kind === 'font');
                      const target = r?.kind === 'font' ? r.f : first?.f;
                      if (target) pick(target.family);
                    }
                  }}
                />
                <Show when={query()}>
                  <button type="button" aria-label={t('Clear search')} onClick={() => setQuery('')}>
                    <Icon name="X" size={12} />
                  </button>
                </Show>
              </div>
              <Show when={missing()}>
                <div class="font-missing">
                  <span>{t('“{current}” is not installed. Choose what to use instead.', { current: current() })}</span>
                  <Checkbox value={everywhere()} onChange={setEverywhere} label={t('In the whole project')} />
                </div>
              </Show>
              <Show when={scripts().length > 1}>
                <div class="font-scripts">
                  <button classList={{ on: script() === null }} onClick={() => setScript(null)}>
                    {t('All')}
                  </button>
                  <For each={scripts()}>
                    {(s) => (
                      <button
                        classList={{ on: script() === s.id }}
                        onClick={() => setScript(script() === s.id ? null : s.id)}
                      >
                        {s.label}
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <div
                class="font-list"
                ref={list}
                onMouseLeave={() => preview(null)}
                onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
              >
                <Show
                  when={rows().length}
                  fallback={
                    <div class="font-empty muted">{fontsLoaded() ? t('No matching fonts') : t('Loading fonts…')}</div>
                  }
                >
                  <div style={{ height: `${offsets()[offsets().length - 1] ?? 0}px`, position: 'relative' }}>
                    <For each={visible()}>
                      {(v) =>
                        v.r.kind === 'head' ? (
                          <div class="font-head" style={{ top: `${v.y}px` }}>
                            {v.r.label}
                          </div>
                        ) : (
                          <FontRow
                            f={v.r.f}
                            y={v.y}
                            active={current() === v.r.f.family}
                            cursor={cursor() === v.i}
                            fav={favoriteFonts().includes(v.r.f.family)}
                            onPick={pick}
                            onHover={() => {
                              setCursor(v.i);
                              preview(v.r.kind === 'font' ? v.r.f.family : null);
                            }}
                          />
                        )
                      }
                    </For>
                  </div>
                </Show>
              </div>
              <div class="font-foot">
                <button class="btn sm" onClick={() => void importFonts()}>
                  <Icon name="Upload" size={12} /> {t('Import font…')}
                </button>
                <button class="btn sm ghost" title={t('Rescan installed fonts')} onClick={() => void reloadFonts()}>
                  <Icon name="RefreshCw" size={12} /> {t('Refresh')}
                </button>
              </div>
            </div>
          </Portal>
        </Show>
      </div>
    </PropertyRow>
  );
}

function FontRow(props: {
  f: FontInfo;
  y: number;
  active: boolean;
  cursor: boolean;
  fav: boolean;
  onPick: (name: string) => void;
  onHover: () => void;
}): JSX.Element {
  const rtlSample = (): boolean => /[\u0590-\u08FF]/.test(sampleFor(props.f));
  return (
    <div
      class="font-opt"
      classList={{ active: props.active, cursor: props.cursor }}
      style={{ top: `${props.y}px` }}
      role="option"
      aria-selected={props.active}
      onMouseEnter={() => props.onHover()}
      onClick={() => props.onPick(props.f.family)}
    >
      <span class="font-name" style={{ 'font-family': cssFamily(props.f.family) }}>
        {props.f.family}
      </span>
      <span
        class="font-sample"
        dir={rtlSample() ? 'rtl' : 'ltr'}
        style={{ 'font-family': cssFamily(props.f.family) }}
        aria-hidden="true"
      >
        {sampleFor(props.f)}
      </span>
      <button
        class="font-fav"
        classList={{ on: props.fav }}
        aria-label={props.fav ? t('Remove from favorites') : t('Add to favorites')}
        onClick={(e) => {
          e.stopPropagation();
          toggleFavorite(props.f.family);
        }}
      >
        <Icon name="Star" size={12} />
      </button>
    </div>
  );
}
