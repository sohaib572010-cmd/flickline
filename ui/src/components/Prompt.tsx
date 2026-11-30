// In-app replacements for window.prompt / window.confirm. WebKitGTK inside
// Tauri does not implement the native JS dialogs (they return null/false
// immediately), so every flow that used them silently did nothing.
import { Show, createSignal, onMount, type JSX } from 'solid-js';
import { Dialog } from './Controls';

type Req =
  | {
      kind: 'text';
      title: string;
      label: string | undefined;
      value: string;
      ok: string;
      resolve: (v: string | null) => void;
    }
  | { kind: 'confirm'; title: string; message: string; ok: string; danger: boolean; resolve: (v: boolean) => void };

const [req, setReq] = createSignal<Req | null>(null);

function cancelPending(): void {
  const prev = req();
  if (!prev) return;
  setReq(null);
  if (prev.kind === 'text') prev.resolve(null);
  else prev.resolve(false);
}

/** Asks for a line of text; resolves null when cancelled. */
export function askText(title: string, value = '', opts: { label?: string; ok?: string } = {}): Promise<string | null> {
  cancelPending();
  return new Promise((resolve) =>
    setReq({ kind: 'text', title, label: opts.label, value, ok: opts.ok ?? 'OK', resolve }),
  );
}

/** Asks for confirmation; resolves false when cancelled. */
export function askConfirm(
  title: string,
  message: string,
  opts: { ok?: string; danger?: boolean } = {},
): Promise<boolean> {
  cancelPending();
  return new Promise((resolve) =>
    setReq({ kind: 'confirm', title, message, ok: opts.ok ?? 'OK', danger: opts.danger ?? false, resolve }),
  );
}

/** True while a prompt is open (blocks editor shortcuts). */
export const promptOpen = (): boolean => req() !== null;

function TextPrompt(props: { r: Extract<Req, { kind: 'text' }> }): JSX.Element {
  let input!: HTMLInputElement;
  const done = (v: string | null): void => {
    setReq(null);
    props.r.resolve(v);
  };
  onMount(() => {
    input.focus();
    input.select();
  });
  return (
    <Dialog
      title={props.r.title}
      width={420}
      onClose={() => done(null)}
      footer={
        <>
          <button class="btn" onClick={() => done(null)}>
            Cancel
          </button>
          <button class="btn primary" onClick={() => done(input.value)}>
            {props.r.ok}
          </button>
        </>
      }
    >
      <label class="prompt-field">
        <Show when={props.r.label}>
          <span class="muted">{props.r.label}</span>
        </Show>
        <input
          ref={input}
          class="field"
          dir="auto"
          value={props.r.value}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === 'Enter') done(input.value);
            if (e.key === 'Escape') done(null);
          }}
        />
      </label>
    </Dialog>
  );
}

function ConfirmPrompt(props: { r: Extract<Req, { kind: 'confirm' }> }): JSX.Element {
  let ok!: HTMLButtonElement;
  const done = (v: boolean): void => {
    setReq(null);
    props.r.resolve(v);
  };
  onMount(() => ok.focus());
  return (
    <Dialog
      title={props.r.title}
      width={420}
      onClose={() => done(false)}
      footer={
        <>
          <button class="btn" onClick={() => done(false)}>
            Cancel
          </button>
          <button
            ref={ok}
            class={`btn ${props.r.danger ? 'danger' : 'primary'}`}
            onClick={() => done(true)}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === 'Escape') done(false);
            }}
          >
            {props.r.ok}
          </button>
        </>
      }
    >
      <p style={{ margin: 0, 'line-height': 1.5 }}>{props.r.message}</p>
    </Dialog>
  );
}

/** Mount once at the app root. */
export function PromptHost(): JSX.Element {
  return (
    <Show when={req()} keyed>
      {(r) => (r.kind === 'text' ? <TextPrompt r={r} /> : <ConfirmPrompt r={r} />)}
    </Show>
  );
}
