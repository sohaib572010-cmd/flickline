# ADR-0015: Headless application core (`cl-app`) under a thin Tauri shell

Status: accepted (2026-11-30)

## Context
PLAN §5 puts commands, events, URI schemes and state wiring in `src-tauri`. That crate needs
WebKitGTK/GTK/libsoup to build (ADR-0014), so logic living there could not be compiled or
tested on the development machine, and it would mix product behaviour (autosave timing, A/V
sync, loop/end handling, export orchestration) with IPC plumbing.

## Decision
Add `crates/cl-app`: one thread-safe `App` that owns the project store, the open session
(`Editor` + `AutosaveScheduler` + the `Arc<Project>` snapshot shared with the engine), the
engine (`Services`, `Playback`, `AudioPlayer`, created on a background thread at startup), the
derived-media cache, settings/keymap and export. Events go through an `EventSink` trait.

`src-tauri` is an adapter: each `#[tauri::command]` calls one `App` method (blocking work on
`spawn_blocking`), `TauriSink` forwards `AppEvent`s with `Emitter::emit`, and the
`cl-frame://` / `cl-media://` handlers call `App::next_frame` / `App::read_media`.

Behaviour decided here:
* **Master clock**: `App::play` starts audio first, then video; the video scheduler reads an
  epoch-bound device clock (`cl-engine::audio`), so a seek during playback never runs video on
  the previous run's clock. Loop wrap and end-of-timeline are handled by the app ticker (15 ms)
  from the audio position, which also emits `clock_sync` every 250 ms.
* **Autosave**: the ticker checks the scheduler every 250 ms (1.5 s debounce, 30 s hard flush),
  saves a cloned snapshot outside the session lock and marks the editor saved only if no edit
  happened meanwhile; status is reported as `autosave_status`.
* **Derived media** (posters, filmstrip sheets, waveform peaks) are generated on first request
  and cached by content hash; concurrent requests share one generator.
* **Edits** run inline on the IPC thread (they are O(project) and far below 5 ms), preserving
  the UI's command order; the UI additionally serializes its commands (`core/actions.ts`).

## Consequences
The whole desktop behaviour is covered by `crates/cl-app/tests/app.rs` (lifecycle, undo,
transactions, autosave, reopen, derived media, GPU playback on the audio clock, end/loop,
export) without a webview. `src-tauri` stays ~400 lines.
