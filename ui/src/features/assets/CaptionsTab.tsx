// Captions panel: every caption as a row to type in, with timing tools.
import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import { Menu, type MenuItem } from '../../components/Controls';
import { NumberField } from '../../components/NumberField';
import * as C from '../../core/captions';
import { closeText, contentOf } from '../../core/textSession';
import { startTyping, type Typing } from '../../core/typing';
import { playhead, playing } from '../../core/store/playback';
import { fps, project } from '../../core/store/project';
import { select, ui } from '../../core/store/ui';
import { t, t as tr } from '../../core/i18n';
import { formatTimecode, parseTimecode, secondsToFlicks } from '../../core/time';

const ROW = 62;

function TimeInput(props: { value: number; label: string; onSet: (t: number) => void }): JSX.Element {
  return (
    <input
      class="captime mono"
      aria-label={props.label}
      title={t('{label} (type a timecode)', { label: props.label })}
      value={formatTimecode(props.value, fps())}
      onFocus={(e) => e.currentTarget.select()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Enter') e.currentTarget.blur();
        if (e.key === 'Escape') {
          e.currentTarget.value = formatTimecode(props.value, fps());
          e.currentTarget.blur();
        }
      }}
      onChange={(e) => {
        const t = parseTimecode(e.currentTarget.value, fps());
        if (t !== null && t !== props.value) props.onSet(t);
        e.currentTarget.value = formatTimecode(props.value, fps());
      }}
    />
  );
}

function Row(props: {
  clip: C.CaptionState;
  top: number;
  active: boolean;
  onFocus: (id: string | null) => void;
  onMenu: (e: MouseEvent, c: C.CaptionState) => void;
}): JSX.Element {
  let el!: HTMLTextAreaElement;
  let typing: Typing | null = null;
  const text = (): string => contentOf(props.clip);
  const cps = (): number => C.charsPerSecond(text(), props.clip.duration);
  createEffect(() => {
    const v = text();
    if (el.value !== v) el.value = v;
  });
  createEffect(() => {
    const f = C.captionFocus();
    if (f?.id !== props.clip.id) return;
    queueMicrotask(() => {
      el.focus({ preventScroll: true });
      el.setSelectionRange(f.at, f.at);
    });
  });
  const stop = (): void => {
    typing?.finish();
    typing = null;
  };
  onCleanup(stop);
  const setTime = (start: number, end: number): void => {
    if (end > start) void C.setTimes([props.clip], [{ id: props.clip.id, start, duration: end - start }]);
  };
  const key = (e: KeyboardEvent): void => {
    // 229: WebKit reports the key that ends a composition after it ended.
    // eslint-disable-next-line @typescript-eslint/no-deprecated
    if (e.isComposing || e.keyCode === 229) return e.stopPropagation();
    if (e.ctrlKey && ['KeyZ', 'KeyY', 'KeyS', 'KeyE'].includes(e.code)) return stop();
    e.stopPropagation();
    const { selectionStart: a, selectionEnd: b, value } = el;
    const list = C.captionList();
    const at = list.findIndex((c) => c.id === props.clip.id);
    const go = (dir: 1 | -1): void => {
      const to = list[at + dir];
      if (!to) return;
      e.preventDefault();
      C.focusCaption({ id: to.id, at: dir > 0 ? 0 : to.kind.text.length });
    };
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      stop();
      if (value.slice(b).trim() && value.slice(0, a).trim()) void C.splitCaption(props.clip, value, a);
      else void C.continueAfter(props.clip);
    } else if (e.key === 'Backspace' && a === 0 && b === 0 && at > 0) {
      e.preventDefault();
      stop();
      void C.mergeCaption(props.clip, -1);
    } else if (e.key === 'Delete' && a === value.length && b === a) {
      e.preventDefault();
      stop();
      void C.mergeCaption(props.clip, 1);
    } else if (e.key === 'ArrowDown' && !value.slice(b).includes('\n')) go(1);
    else if (e.key === 'ArrowUp' && !value.slice(0, a).includes('\n')) go(-1);
    else if (e.key === 'Escape') el.blur();
  };
  return (
    <div
      class="caprow"
      classList={{ active: props.active, selected: ui.selection.includes(props.clip.id) }}
      style={{ top: `${props.top}px`, height: `${ROW - 4}px` }}
      onContextMenu={(e) => props.onMenu(e, props.clip)}
      onClick={(e) => {
        if (e.target.closest('button, input')) return;
        C.showCaption(props.clip);
        select([props.clip.id]);
      }}
    >
      <div class="captimes">
        <TimeInput
          label={t('Start')}
          value={props.clip.start}
          onSet={(t) => setTime(t, props.clip.start + props.clip.duration)}
        />
        <TimeInput
          label={t('End')}
          value={props.clip.start + props.clip.duration}
          onSet={(t) => setTime(props.clip.start, t)}
        />
      </div>
      <textarea
        ref={el}
        dir="auto"
        aria-label={t('Caption text')}
        placeholder={t('Caption')}
        spellcheck={false}
        onFocus={() => {
          closeText();
          C.showCaption(props.clip);
          select([props.clip.id]);
          props.onFocus(props.clip.id);
        }}
        onBlur={() => {
          stop();
          props.onFocus(null);
        }}
        onCompositionStart={() => (typing ??= startTyping(props.clip.id, 'kind.text')).composing(true)}
        onCompositionEnd={() => typing?.composing(false)}
        onInput={() => (typing ??= startTyping(props.clip.id, 'kind.text')).input(el.value, el.selectionEnd)}
        onKeyDown={key}
      />
      <div class="capside">
        <span
          class="cps"
          classList={{ fast: cps() > C.FAST_READING }}
          title={t('Reading speed: {cps} characters per second{time}', {
            cps: cps().toFixed(0),
            time: cps() > C.FAST_READING ? t(' – hard to read in time') : '',
          })}
        >
          {cps().toFixed(0)}
        </span>
        <button class="icon-btn" aria-label={t('Delete caption')} onClick={() => void C.deleteCaption(props.clip)}>
          <Icon name="Trash2" size={13} />
        </button>
      </div>
    </div>
  );
}

function Tools(props: { list: C.CaptionState[] }): JSX.Element {
  const [shift, setShift] = createSignal(0.5);
  const [gap, setGap] = createSignal(2);
  const [max, setMax] = createSignal(42);
  // Two or more selected captions limit the tools to them.
  const some = (): C.CaptionState[] => {
    const sel = props.list.filter((c) => ui.selection.includes(c.id));
    return sel.length > 1 ? sel : props.list;
  };
  const move = (dir: 1 | -1): void => {
    const l = some();
    void C.setTimes(l, C.shifted(l, dir * secondsToFlicks(shift())));
  };
  return (
    <div class="captools">
      <div class="hint">
        {some().length === props.list.length
          ? t('Applies to all {n} captions', { n: props.list.length })
          : t('Applies to {n} selected captions', { n: some().length })}
      </div>
      <label>{t('Shift by')}</label>
      <NumberField
        aria-label={t('Shift by')}
        value={shift()}
        min={0.01}
        max={3600}
        step={0.1}
        decimals={2}
        unit="s"
        onInput={setShift}
      />
      <span class="btn-row">
        <button class="btn" onClick={() => move(-1)}>
          {t('Earlier')}
        </button>
        <button class="btn" onClick={() => move(1)}>
          {t('Later')}
        </button>
      </span>
      <label>{t('Gap at least')}</label>
      <NumberField aria-label={t('Largest gap')} value={gap()} min={0} max={60} step={1} unit="fr" onInput={setGap} />
      <button
        class="btn"
        title={t('Shortens captions that overlap or nearly touch the next one')}
        onClick={() => {
          const l = some();
          void C.setTimes(l, C.spaced(l, gap() * C.oneFrame(), C.oneFrame()));
        }}
      >
        {t('Fix gaps')}
      </button>
      <label>{t('Line length')}</label>
      <NumberField aria-label={t('Line length')} value={max()} min={8} max={120} step={1} onInput={setMax} />
      <button class="btn" onClick={() => void C.wrapCaptions(some(), max())}>
        {t('Break lines')}
      </button>
      <label>{t('Stretch')}</label>
      <span class="muted">{t('to the playhead')}</span>
      <button
        class="btn"
        title={t('Scales all times so the last caption ends at the playhead')}
        onClick={() => {
          const l = some();
          void C.setTimes(l, C.stretched(l, playhead()));
        }}
      >
        {t('Stretch')}
      </button>
    </div>
  );
}

export function CaptionsTab(props: { importOnly?: boolean }): JSX.Element {
  let box!: HTMLDivElement;
  const [find, setFind] = createSignal('');
  const [repl, setRepl] = createSignal('');
  const [matchCase, setMatchCase] = createSignal(false);
  const [tools, setTools] = createSignal<'find' | 'timing' | null>(null);
  const [scroll, setScroll] = createSignal(0);
  const [height, setHeight] = createSignal(400);
  const [focused, setFocused] = createSignal<string | null>(null);
  const [menu, setMenu] = createSignal<{ x: number; y: number; items: MenuItem[] } | null>(null);

  const all = createMemo(C.captionList);
  const list = createMemo(() => {
    const q = tools() === 'find' ? find() : '';
    if (!q) return all();
    const norm = (s: string): string => (matchCase() ? s : s.toLocaleLowerCase());
    return all().filter((c) => norm(c.kind.text).includes(norm(q)));
  });
  const active = createMemo(() => {
    const t = playhead();
    return list().findIndex((c) => c.start <= t && t < c.start + c.duration);
  });
  /** Rows on screen, plus the one being edited (it must not lose the keyboard). */
  const rows = createMemo(() => {
    const from = Math.max(0, Math.floor(scroll() / ROW) - 4);
    const to = Math.ceil((scroll() + height()) / ROW) + 4;
    const l = list();
    const out = l.slice(from, to);
    const f = focused();
    const fi = f ? l.findIndex((c) => c.id === f) : -1;
    const fc = l[fi];
    if (fc && (fi < from || fi >= to)) out.push(fc);
    return out;
  });
  const index = createMemo(() => new Map(list().map((c, i) => [c.id, i])));
  const reveal = (i: number): void => {
    if (!box || i < 0) return;
    if (i * ROW < box.scrollTop) box.scrollTop = i * ROW;
    else if ((i + 1) * ROW > box.scrollTop + box.clientHeight) box.scrollTop = (i + 1) * ROW - box.clientHeight + 8;
    setScroll(box.scrollTop);
  };
  createEffect(on(active, (i) => playing() && !focused() && reveal(i), { defer: true }));
  createEffect(
    on(C.captionFocus, (f) => {
      if (!f) return;
      setFocused(f.id);
      queueMicrotask(() => reveal(index().get(f.id) ?? -1));
    }),
  );
  onMount(() => {
    if (!box) return;
    const ro = new ResizeObserver(() => setHeight(box.clientHeight));
    ro.observe(box);
    onCleanup(() => ro.disconnect());
  });
  const rowMenu = (e: MouseEvent, c: C.CaptionState): void => {
    if ((e.target as Element).closest('textarea:focus')) return;
    e.preventDefault();
    const t = Math.round(playhead());
    const end = c.start + c.duration;
    const time = (start: number, stop: number): void =>
      void C.setTimes([c], [{ id: c.id, start, duration: stop - start }]);
    setMenu({
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: tr('Start at playhead'), disabled: t >= end, action: () => time(t, end) },
        { label: tr('End at playhead'), disabled: t <= c.start, action: () => time(c.start, t) },
        { separator: true },
        { label: tr('Merge with previous'), action: () => void C.mergeCaption(c, -1) },
        { label: tr('Merge with next'), action: () => void C.mergeCaption(c, 1) },
        { separator: true },
        { label: tr('Select all captions'), action: () => select(C.captionList().map((x) => x.id)) },
        { label: tr('Delete'), action: () => void C.deleteCaption(c) },
      ],
    });
  };
  return (
    <div class="tab-body col captab">
      <div class="atoolbar">
        <Show when={!props.importOnly}>
          <button
            class="btn"
            title={t('Add a caption at the playhead (Ctrl+Shift+T)')}
            onClick={() => void C.addCaption()}
          >
            <Icon name="Plus" size={14} /> {t('Add caption')}
          </button>
        </Show>
        <button class="btn" title={t('SRT, VTT, LRC, ASS or SSA')} onClick={C.pickCaptionFile}>
          <Icon name="FileUp" size={14} /> {t('Import file')}
        </button>
        <Show when={!props.importOnly && all().length}>
          <button
            class="btn"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({
                x: r.left,
                y: r.bottom + 4,
                items: (['srt', 'vtt', 'lrc'] as const).map((f) => ({
                  label: f.toUpperCase(),
                  action: () => void C.exportCaptionFile(f),
                })),
              });
            }}
          >
            <Icon name="FileDown" size={14} /> {t('Export')}
          </button>
          <span class="grow" />
          <button
            class="btn"
            title={t('Select all captions to change their look together')}
            onClick={() => select(all().map((c) => c.id))}
          >
            {t('Style all')}
          </button>
          <button
            class={`btn ${tools() === 'timing' ? 'active' : ''}`}
            aria-expanded={tools() === 'timing'}
            onClick={() => setTools((t) => (t === 'timing' ? null : 'timing'))}
          >
            {t('Timing')}
          </button>
          <button
            class={`icon-btn ${tools() === 'find' ? 'active' : ''}`}
            aria-label={t('Find and replace')}
            aria-expanded={tools() === 'find'}
            onClick={() => setTools((t) => (t === 'find' ? null : 'find'))}
          >
            <Icon name="Search" size={14} />
          </button>
        </Show>
      </div>
      <Show when={!props.importOnly}>
        <Show when={tools() === 'find' && all().length}>
          <div class="atoolbar find" onKeyDown={(e) => e.stopPropagation()}>
            <input
              class="field sm"
              placeholder={t('Find')}
              value={find()}
              onInput={(e) => setFind(e.currentTarget.value)}
            />
            <input
              class="field sm"
              placeholder={t('Replace with')}
              value={repl()}
              onInput={(e) => setRepl(e.currentTarget.value)}
            />
            <button
              class={`btn ${matchCase() ? 'active' : ''}`}
              title={t('Match upper and lower case')}
              aria-pressed={matchCase()}
              onClick={() => setMatchCase((v) => !v)}
            >
              {t('Aa')}
            </button>
            <button
              class="btn"
              disabled={!find()}
              onClick={() => void C.replaceInCaptions(find(), repl(), matchCase())}
            >
              {t('Replace all')}
            </button>
          </div>
        </Show>
        <Show when={tools() === 'timing' && all().length}>
          <Tools list={all()} />
        </Show>
        <Show when={!all().length}>
          <div class="empty-note muted">
            {t(
              'Add captions as you listen, or import a subtitle file. Enter goes to the next caption or splits the text at the cursor; Shift+Enter breaks the line; Backspace at the start joins with the caption before.',
            )}
          </div>
        </Show>
        <div
          ref={box}
          class="caplist"
          classList={{ empty: !all().length }}
          onScroll={(e) => setScroll(e.currentTarget.scrollTop)}
        >
          <div style={{ height: `${list().length * ROW}px`, position: 'relative' }}>
            <For each={rows()}>
              {(c) => (
                <Show when={project.clips[c.id]}>
                  <Row
                    clip={c}
                    top={(index().get(c.id) ?? 0) * ROW}
                    active={index().get(c.id) === active()}
                    onFocus={(id) => setFocused((cur) => id ?? (cur === c.id ? null : cur))}
                    onMenu={rowMenu}
                  />
                </Show>
              )}
            </For>
          </div>
        </div>
      </Show>
      <Show when={menu()}>{(m) => <Menu {...m()} onClose={() => setMenu(null)} />}</Show>
    </div>
  );
}
