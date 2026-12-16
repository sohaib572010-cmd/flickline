import { For, Show, createSignal, type JSX } from 'solid-js';
import { Icon } from '../../components/Icon';
import * as A from '../../core/actions';
import { api } from '../../core/ipc';
import type { Clip, Command } from '../../core/ipc/model';
import { project, trackList, clipsOf } from '../../core/store/project';
import { select, toast } from '../../core/store/ui';
import { playhead } from '../../core/store/playback';
import { parseCaptionsWithWarnings, formatSrt } from '../../core/captions';
import { formatTimecode, secondsToFlicks } from '../../core/time';
import { fps } from '../../core/store/project';
import { uuidv7 } from '../../core/util';

function captionClip(text: string, start: number, duration: number): Clip {
  return {
    id: uuidv7(),
    name: text.slice(0, 24),
    start,
    duration,
    enabled: true,
    kind: {
      type: 'caption',
      text,
      style: {
        fontFamily: 'Sans',
        fontSize: 54,
        bold: false,
        italic: false,
        underline: false,
        case: 'default',
        color: { r: 1, g: 1, b: 1, a: 1 },
        gradient: null,
        letterSpacing: 0,
        lineSpacing: 1.2,
        align: 'center',
        valign: 'middle',
        stroke: { enabled: true, color: { r: 0, g: 0, b: 0, a: 1 }, width: 6 },
        background: {
          enabled: false,
          color: { r: 0, g: 0, b: 0, a: 1 },
          opacity: 1,
          roundness: 0.2,
          paddingX: 24,
          paddingY: 12,
        },
        shadow: { enabled: false, color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 0.6, blur: 8, distance: 6, angle: 45 },
        glow: { enabled: false, color: { r: 0.13, g: 0.83, b: 0.85, a: 1 }, intensity: 0.8, radius: 16 },
        presetId: null,
      },
      visual: {
        position: { base: { x: 0, y: 0.75 } },
        scale: { base: { x: 1, y: 1 } },
        uniformScale: true,
        rotation: { base: 0 },
        opacity: { base: 1 },
        blendMode: 'normal',
        crop: { rect: { x: 0, y: 0, w: 1, h: 1 }, ratio: null, rotation: 0 },
        flipH: false,
        flipV: false,
        rotate90: 0,
      },
    },
    transitionOut: null,
    link: null,
    attachedTo: null,
  };
}

export function CaptionsTab(props: { importOnly?: boolean }): JSX.Element {
  const [find, setFind] = createSignal('');
  const [repl, setRepl] = createSignal('');
  const captions = (): Clip[] =>
    trackList()
      .filter((t) => t.kind === 'caption')
      .flatMap((t) => clipsOf(t.id));
  const importFile = async (): Promise<void> => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.srt,.vtt,.lrc';
    const file = await new Promise<File | undefined>((r) => {
      input.onchange = () => r(input.files?.[0]);
      input.click();
    });
    if (!file) return;
    const ext = file.name.split('.').pop()?.toLowerCase();
    const fmt = ext === 'vtt' ? 'vtt' : ext === 'lrc' ? 'lrc' : 'srt';
    const { cues, warnings } = parseCaptionsWithWarnings(await file.text(), fmt);
    if (!cues.length) return toast('No captions found in file', 'error');
    const commands: Command[] = cues.map((c) => ({
      type: 'insertClips',
      at: c.start,
      track: { type: 'auto' },
      clips: [captionClip(c.text, 0, c.end - c.start)],
    }));
    await A.run({ type: 'batch', label: 'Import captions', commands });
    if (warnings.length) {
      const at = warnings.map((w) => w.lines.join('/')).join(', ');
      toast(
        `Imported ${cues.length} captions. ${warnings.length} missing blank line${warnings.length > 1 ? 's' : ''} between cues (check source lines ${at})`,
        'error',
      );
      for (const w of warnings) console.warn(`${file.name}: line ${w.lines.join('/')}: ${w.msg}`);
    } else toast(`Imported ${cues.length} captions`);
  };
  const exportCaps = async (fmt: 'srt' | 'vtt' | 'lrc'): Promise<void> => {
    if (api().kind === 'tauri') {
      try {
        const saved = await api().exportCaptions(null, fmt);
        if (saved) toast(`Exported captions to ${saved}`);
      } catch (e) {
        toast(String(e), 'error');
      }
      return;
    }
    const cues = captions().map((c) => ({
      start: c.start,
      end: c.start + c.duration,
      text: c.kind.type === 'caption' ? c.kind.text : '',
    }));
    const blob = new Blob([formatSrt(cues)], { type: 'text/plain' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `${project.name}.${fmt}`;
    a.click();
  };
  const add = async (): Promise<void> => {
    const c = captionClip('Caption', 0, secondsToFlicks(2));
    if (await A.run({ type: 'insertClips', at: playhead(), track: { type: 'auto' }, clips: [c] })) select([c.id]);
  };
  const setText = (c: Clip, text: string): void =>
    void A.run({ type: 'setClipProps', id: c.id, patch: { name: text.slice(0, 24), kind: { text } } }, true);
  const splitAt = async (c: Clip, pos: number): Promise<void> => {
    if (c.kind.type !== 'caption') return;
    const text = c.kind.text;
    const a = text.slice(0, pos).trim();
    const b = text.slice(pos).trim();
    if (!a || !b) return;
    const cut = c.start + Math.round((c.duration * pos) / Math.max(1, text.length));
    await A.run({
      type: 'batch',
      label: 'Split caption',
      commands: [{ type: 'split', time: cut, scope: { type: 'clips', ids: [c.id] } }],
    });
    setText(c, a);
    const right = captions().find((x) => x.start === cut);
    if (right) setText(right, b);
  };
  const replaceAll = async (): Promise<void> => {
    if (!find()) return;
    const commands: Command[] = captions()
      .filter((c) => c.kind.type === 'caption' && c.kind.text.includes(find()))
      .map((c) => ({
        type: 'setClipProps',
        id: c.id,
        patch: { kind: { text: c.kind.type === 'caption' ? c.kind.text.replaceAll(find(), repl()) : '' } },
      }));
    if (commands.length) await A.run({ type: 'batch', label: 'Replace captions', commands });
  };
  return (
    <div class="tab-body col">
      <div class="atoolbar">
        <Show when={!props.importOnly}>
          <button class="btn" onClick={() => void add()}>
            <Icon name="Plus" size={14} /> Add caption
          </button>
        </Show>
        <button class="btn" onClick={() => void importFile()}>
          <Icon name="FileUp" size={14} /> Import SRT/VTT/LRC
        </button>
        <Show when={!props.importOnly && captions().length}>
          <button class="btn" onClick={() => void exportCaps('srt')}>
            <Icon name="FileDown" size={14} /> Export SRT
          </button>
          <button class="btn" onClick={() => void exportCaps('vtt')}>
            VTT
          </button>
        </Show>
      </div>
      <Show when={!props.importOnly}>
        <Show
          when={captions().length}
          fallback={
            <div class="empty-note muted">
              Add captions manually or import a subtitle file. Enter splits a caption at the cursor; Shift+Enter inserts
              a line break.
            </div>
          }
        >
          <div class="atoolbar">
            <input
              class="field sm"
              placeholder="Find"
              value={find()}
              onInput={(e) => setFind(e.currentTarget.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
            <input
              class="field sm"
              placeholder="Replace"
              value={repl()}
              onInput={(e) => setRepl(e.currentTarget.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
            <button class="btn" onClick={() => void replaceAll()}>
              Replace all
            </button>
          </div>
          <div class="caplist">
            <For each={captions()}>
              {(c) => (
                <div class="caprow" onClick={() => A.seek(c.start)}>
                  <span class="mono muted">{formatTimecode(c.start, fps())}</span>
                  <textarea
                    rows={1}
                    dir="auto"
                    value={c.kind.type === 'caption' ? c.kind.text : ''}
                    onKeyDown={(e) => {
                      e.stopPropagation();
                      if (e.key === 'Enter' && !e.shiftKey) {
                        e.preventDefault();
                        void splitAt(c, e.currentTarget.selectionStart);
                      }
                    }}
                    onChange={(e) => setText(c, e.currentTarget.value)}
                  />
                  <button
                    class="icon-btn"
                    aria-label="Delete caption"
                    onClick={(e) => (
                      e.stopPropagation(),
                      void A.run({ type: 'deleteClips', ids: [c.id], ripple: false })
                    )}
                  >
                    <Icon name="Trash2" size={13} />
                  </button>
                </div>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </div>
  );
}
