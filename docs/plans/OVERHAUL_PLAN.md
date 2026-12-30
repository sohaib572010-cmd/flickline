# Flickline overhaul: implementation plan

Audited against commit `72c0687` (v0.1.5) on 2026-12-30. Line numbers refer to that commit; when they
have drifted, search for the function name given next to them.

**Goal.** Turn Flickline into a complete, dependable desktop video editor that can replace CapCut
desktop, with professional responsiveness. The owner's priorities, in order:

1. Text entry and text controls are smooth.
2. Sticker (overlay) placement is smooth.
3. Timeline controls are smooth.
4. The whole application responds fast.
5. The editing logic is correct.
6. The missing professional features exist, end to end. AI features are excluded.

**Reader.** You are the implementing agent and have no other context. Read sections 1 to 5 in full before
writing code, then work through the phases in section 7 in order. Sections 4 and 6 are the reference
for *what is wrong* and *what each feature must do*; section 7 says *when*.

## 0. Ground rules

- Licence stays GPL-3.0-or-later. New dependencies must be GPL-compatible. New bundled assets must be
  original, CC0 or OFL, and recorded in `docs/LICENSING.md`.
- The app stays offline: no telemetry, accounts, cloud or remote assets. The existing optional update
  check and self-updater are the only network users.
- Linux and Windows are both supported. Never assume `/` separators, POSIX rename semantics or VAAPI.
- Every existing project must keep opening and must render the same, except where a listed defect fix
  changes a wrong result. Those exceptions are named in the defect table.
- Finish features end to end: model, evaluation, render, mix, export, UI, undo, save/load, tests. If a
  feature cannot be finished, leave it out of the UI and say so in `docs/PROGRESS.md`. Never ship a
  control that does nothing. (The audit found several: D-T04, D-S10, D-I07.)
- Out of scope: auto-captions, background removal, text to speech, generative anything, translation,
  cloud templates, stock libraries, direct upload to social sites.
- Do not touch `/home/sohaib/dev/Flickline/~`. It is an ignored directory made by defect D-X01 and may
  hold the owner's exports. Do not use the owner's own projects or settings for testing (section 2.4).
- Keep each task a reviewable unit, and keep all checks in 2.2 green at the end of every phase.

---

## 1. Architecture as it really is

### 1.1 Processes and crates

One Tauri 2 process hosts a WebView UI (WebKitGTK 4.1 on Linux, WebView2 on Windows) and the Rust core.
FFmpeg runs as external `ffmpeg`/`ffprobe` child processes, not as a linked library.

| Path | Role |
|---|---|
| `crates/cl-core` | `Time` (integer flicks, 705,600,000 per second), `Rational`, ids, `Vec2`, `Color`, timecode |
| `crates/cl-model` | `Project`, all commands (`command.rs`), edit semantics (`edit.rs`), invariants (`validate.rs`), diff undo (`undo.rs`, `patch.rs`), frame evaluation (`eval.rs`), easing, speed curves. No I/O. Also compiled to WASM |
| `crates/cl-media` | Probe, FFmpeg decode pool with read-ahead, images, PCM, thumbnails, waveforms, proxies, stabilisation analysis |
| `crates/cl-render` | wgpu 30 compositor (`renderer.rs`), WGSL (`shaders/`), CPU text rasteriser on cosmic-text 0.19 (`text.rs`), LUTs |
| `crates/cl-audio` | Mixer, limiter, WSOLA stretch, voice FX, denoise, loudness, beats, cpal output, recorder |
| `crates/cl-engine` | `Services` (renderer + media), playback thread (`playback.rs`), audio engine, `FrameSlot` (`transport.rs`), CLF1 packets (`packet.rs`) |
| `crates/cl-export` | Encoder probing, FFmpeg pipe export, GIF, audio-only, still frame |
| `crates/cl-assets` | Built-in effects, transitions, filters, text presets/templates, stickers, SFX |
| `crates/cl-project-io` | Project store, atomic save, backups, autosave scheduler, migration, captions, settings |
| `crates/cl-app` | `App`: the application core without Tauri. Session, commands, jobs, events |
| `crates/cl-cli` | Headless tools and benchmarks (`flickline-cli`) |
| `crates/cl-bindings` | Generates `ui/src/core/ipc/bindings.ts` and `catalog.json` |
| `crates/cl-wasm` | `WasmEditor` used by the UI's mock backend |
| `src-tauri` | Tauri shell. **Separate workspace** with its own `Cargo.lock`; target dir is `target/tauri` |
| `ui` | SolidJS 1.9 + TypeScript 6 + Vite 8. No component library |

### 1.2 The edit path

1. UI code calls `run(cmd)` in `ui/src/core/actions.ts:60`. All model traffic goes through one promise
   FIFO (`serial`).
2. `invoke('apply_command')` reaches `src-tauri/src/commands.rs:84`. It is a **synchronous** Tauri
   command, so it runs on the main (GTK) thread.
3. `App::apply_command` → `edit_inner` (`crates/cl-app/src/app.rs:516`): `Editor::apply` clones the
   project, executes, normalises, validates and diffs. `edit_inner` then clones the whole project again
   for the snapshot, and publishes `Arc<Project>` to the engine.
4. The result has `rev`, entity changes and undo labels. `applyResult` (`ui/src/core/store/project.ts`)
   requires `rev == project.rev + 1`; otherwise the UI reloads a full snapshot.
5. Gestures wrap many `apply_command` calls between `beginTxn` and `commitTxn`; commit stores one undo
   entry. While a transaction is open, autosave waits and undo is refused.
6. `rafThrottle` (`ui/src/core/util.ts:32`) allows one live edit in flight; the newest value wins.

### 1.3 The frame path

Playback thread renders at panel resolution → I420 readback → `FramePacket` in `FrameSlot` → UI
long-polls `cl-frame://localhost/next?after=<seq>` sequentially → `FrameRing.pick(clock, playing)` →
WebGL2 upload and draw (`ui/src/features/player/presenter.ts`). Header is 48 bytes; **offset 44 is a
reserved u32** which this plan uses. Flags: `PAUSED=1`, `SCRUB=2`, `FLUSH=4`.

### 1.4 Facts to rely on

- `SetClipProps` is an RFC 7386 merge patch, extended so numeric keys index arrays. It cannot change
  `id`, `start`, `duration` or the clip kind tag. `null` deletes/sets null.
- Magnet: the main track is gapless; `normalize` (`edit.rs:1489`) compacts it after **every** command.
  `attached_to` is recomputed by `reattach`; overlays follow their main clip in `follow_main`.
- Text styles are authored against a canvas whose short side is 1080. Sticker base box is 40 % of the
  canvas short side, aspect preserved. Media base box is "fit in canvas".
- `position` is canvas-normalised (`±1` = edges, y down). Mask `center` is **layer**-normalised and mask
  `size` is in units of the layer's short side.
- Audio is mixed at 48 kHz stereo f32. Export output is Rec.709 SDR 8-bit 4:2:0 for all codecs except the
  encoder's own conversion for ProRes. HDR (PQ/HLG) sources are tone-mapped.
- `Project.schema` is 1. `migrate()` rejects newer schemas and validates on open: a project that violates
  an invariant does not open. Never add an invariant that old files can violate without a migration.
- The mock UI (`pnpm dev:mock`) runs `cl-model` in WASM with a 2D-canvas preview. Commands added to
  `Command` appear there after rebuilding the WASM; new *backend* methods need a mock implementation in
  `ui/src/core/ipc/mock.ts` and an entry in the `Backend` interface (`ui/src/core/ipc/backend.ts`).
- The engine itself is fast. The slowness and roughness the owner feels comes from UI architecture
  (undo transactions as the live path, wrong hit testing, opaque text editor), CPU text effects, and
  frame transport.

### 1.5 Already present: do not plan or build again

Multicam with audio sync, stabilisation, scene split, silence removal, denoise, 10 voice effects, beat
detection, loudness normalisation, speed curves, freeze, reverse, 6 masks, chroma key, 17 blend modes,
HSL/curves/wheels, 39 LUTs and `.cube` import, 51 effects, 42 transitions, 62 animations, 44 text styles,
40 text animations, 12 templates, 297 stickers and import, 36 SFX, SRT/VTT/LRC import/export and
find/replace, keyframe graph panel, motion blur, compound clips, groups, add/jump markers, proxies, relink,
cover, safe zones and grid, shortcut editor with presets, light/dark themes, voice-over recording,
GIF/ProRes/AV1/VP9/HEVC/H.264 export, still frame, self-updater, crash recovery and rotating backups,
HDR→SDR tone mapping, font picker with script filter, favourites, recents and import.

---

## 2. Build, run, test and benchmark on this machine

Machine: 12 cores, 7.6 GB RAM (often about 2–3 GB free), RTX 2050, Fedora 45, Wayland. rustc 1.100.1,
cargo-nextest 0.9.152, Node 22, pnpm 10.0.0, ffmpeg 9.0.3, WebKitGTK 2.54.5. **Always limit parallelism
(`-j 4`) and never run two heavy builds at once.** All commands below were run during the audit unless
marked *(not run)*.

### 2.1 Setup

```bash
cd /home/sohaib/dev/Flickline
source ~/.cargo/env
eval "$(scripts/dev-shim.sh)"      # needed before anything that builds src-tauri or cl-audio --features output
```

### 2.2 The checks (all must be green at the end of each phase)

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -j 4 -- -D warnings
cargo run -q -j 4 -p cl-bindings -- --check          # regenerate with: cargo run -q -p cl-bindings
PROPTEST_CASES=1000 cargo nextest run --workspace --build-jobs 4 --test-threads 4 --no-fail-fast
(cd src-tauri && cargo clippy -j 4 --all-targets -- -D warnings && cargo test -j 4)
pnpm typecheck && pnpm lint && pnpm test && pnpm build
pnpm --filter flickline-ui build:mock && ls scripts/e2e   # run.sh drives the scripts in offscreen WebKitGTK
```

`cargo build -q -j 4 -p cl-wasm --target wasm32-unknown-unknown --release` works here (28 s).
`scripts/build-wasm.sh` additionally runs `wasm-bindgen` 0.2.130 (installed) and rewrites the tracked
files in `ui/src/core/wasm/` *(not run)*. **Run it after every change to `cl-model`**, or the mock tests
the old model.

### 2.3 Running the app

- A default `src-tauri` build embeds `ui/dist`, so run `pnpm build` first:
  `cd src-tauri && cargo build -j 4`, binary at `target/tauri/debug/flickline`.
- With a dev server: `cargo build -j 4 --no-default-features --features output`, which loads
  `http://localhost:1420` (`pnpm dev`). Rebuild with default features afterwards.
- UI only: `pnpm dev:mock`. Offscreen: `scripts/ui-harness.py <script.js> [project.json] [--shot x.png]`.

### 2.4 Isolation (mandatory)

The desktop is the owner's live session. Always run the app and CLI with throw-away directories and close
every window and server you start:

```bash
T=$(mktemp -d); export HOME=$T XDG_CONFIG_HOME=$T/c XDG_CACHE_HOME=$T/ca XDG_DATA_HOME=$T/d XDG_STATE_HOME=$T/s XDG_VIDEOS_DIR=$T/v
```
Set these only in the subshell that launches the app, after `source ~/.cargo/env`. Projects then live in
`$XDG_VIDEOS_DIR/Flickline/Projects/<id>/project.json`; copy a generated project there to open it.

### 2.5 Media, projects and benchmarks

```bash
cargo build --release -j 4 -p cl-cli
C=target/release/flickline-cli
$C gen-media --out $T/m --seconds 20
$C new-project --out $T/p.json --title "Hello مرحبا" --effect fx.oldtv --transition tr.mix \
   --filter lut.tealorange --media $T/m/long_1080p30.mp4 $T/m/mandel_720p25.mp4 $T/m/uhd_hevc.mp4
$C export $T/p.json --preset 1080p-h264 --out $T/a.mp4
$C gen-stress --help ; $C bench model --help ; $C bench render --help ; $C bench scrub --help ; $C bench playback --help
python3 scripts/bench-timeline.py
python3 scripts/bench-transport.py     # overwrites docs/bench/transport.json: restore it unless you mean to update it
```

---

## 3. Baseline

### 3.1 Test status at the audited commit

| Check | Result |
|---|---|
| `cargo fmt --check`, workspace clippy, bindings `--check` | pass |
| `cargo nextest` (workspace, `PROPTEST_CASES=1000`) | **188 passed, 2 skipped**, 15.4 s |
| `src-tauri` clippy; `cargo test` | pass; 7 passed, 1 ignored |
| `pnpm typecheck`, `prettier --check` | pass |
| `pnpm lint` | **fails** (1 error, `Icon.tsx`) |
| `pnpm test` | **fails**: 7 of 13 files do not load (45 tests pass) |
| `pnpm build` | **fails** |

The three UI failures have one local cause, D-B01: damaged files in `node_modules`, not source code. In a
scratch copy with the file names repaired: eslint passes, **vitest 13/13 files, 82 tests pass**, mock build
passes, and all five e2e scripts pass.

### 3.2 Measured numbers

| Measurement | p50 | p95 | Notes |
|---|---|---|---|
| Model apply, 1000 clips | 0.58 ms | 0.74 ms | load 34 ms, evaluate 0.002 ms |
| Render 1080p, 3 layers | 2.4 ms | 2.9 ms | unique frames 4.3 / 5.5 ms |
| Scrub, demo project, drag | 1.2 ms | 31.6 ms | p99 134; far seeks 1.3 / 153 / 213 ms |
| Scrub, stress project, drag | 2.2 ms | 3.0 ms | |
| Playback stress 20 s at 960×540 | – | – | 605/600 frames, 0 dropped |
| Timeline paint, 1000 clips | 1 ms | 2 ms | max 3 ms |
| Text raster, plain 72 px / 160 px | 0.2 / 1.6 ms | | CPU |
| Text raster, stroke+shadow+glow+box 72 / 160 px | 9.4 / **34 ms** | | CPU, repeated on every colour, size or animation frame |
| Backend apply→frame ready (960×540), plain / styled text | 4.0 / 5.7 ms | 6.0 / 7.3 ms | |
| Transport, 1080p packet / 720p packet | 8 / 5 ms | p99 16 / 10 ms | custom scheme, sequential |
| Export 33 s project, 1080p H.264 NVENC / HEVC NVENC | 5.4× / 5.8× realtime | | 720p VP9 0.86×, x264 27 s |

Full application (real Tauri build, isolated directories), input to WebGL draw:

| Interaction | Small project (2 clips) p50 / p95 | 1000-clip project p50 / p95 |
|---|---|---|
| IPC round trip | 0 / 1 ms | 0 / 1 ms |
| `run(cmd)` applied in UI store | 3 / 5 ms | **9 / 13 ms** |
| Command → draw | 18–26 / 20–30 ms | **38 / 43 ms** |
| Typing in inspector → draw | 17 / 21 ms (max 34) | 29 / 30 ms |
| Player gizmo drag step → draw | 19 / 24 ms | **38 / 45 ms** |
| Scrub → draw | 15 / 18 ms | 24 / 26 ms |
| Open project | – | 236 ms |

Export peak resident memory of the CLI was 1.6 GB, which matters on this 7.6 GB machine.

### 3.3 Targets (acceptance numbers for the overhaul)

Measured in the real app with the harness from task P0.6, release build, 1080p60 display.

| Interaction | Small project | 1000 clips |
|---|---|---|
| On-screen reaction of caret, gizmo box, slider thumb, dragged clip | same animation frame, ≤ 16.7 ms p95 | same |
| Typed character → rendered frame | p50 ≤ 17, p95 ≤ 25, max ≤ 50 ms | p95 ≤ 33 ms |
| Styled text (stroke+shadow+glow+box, 160 px) typed → frame | p95 ≤ 33 ms | p95 ≤ 40 ms |
| Gizmo or slider step → frame | p50 ≤ 17, p95 ≤ 25 ms | p95 ≤ 33 ms |
| Scrub step → frame, cached/proxy media | p95 ≤ 25 ms | p95 ≤ 33 ms |
| Timeline paint | p95 ≤ 4 ms | p95 ≤ 4 ms |
| Long tasks > 50 ms on UI main thread during any gesture | 0 | 0 |
| Undo entries created by one gesture | exactly 1, or 0 when nothing changed | same |

If a target proves unreachable on this hardware, record the measured number and the limiting stage in
`docs/PROGRESS.md`; do not quietly drop it.

---

## 4. Defects

Status: **R** = reproduced by running it; **T** = confirmed by tracing the code path end to end;
**S** = suspected, verify first and close it with a note if it is not real. "Test" is how to prove the fix.
Paths are shortened: `edit.rs` = `crates/cl-model/src/edit.rs`, `app.rs` = `crates/cl-app/src/app.rs`,
`text.rs`/`renderer.rs` = `crates/cl-render/src/…`, `Player.tsx`, `Timeline.tsx`, `render.ts`,
`panels.tsx`, `rows.tsx` = under `ui/src/features/…`, `actions.ts` = `ui/src/core/actions.ts`.

### 4.1 Build and tooling

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-B01 | R | local `node_modules/.pnpm/lucide-solid@1.84.0*/…/icons/` | 8 files named `sixteenth-notes.*` were renamed `sixwomanth-notes.*` on this machine. Lint, 7 test files and the build fail. The registry tarball is fine | Reinstall: `pnpm install --force --frozen-lockfile`; if names stay wrong, delete that one package directory and reinstall. Not a source change | `find node_modules -name 'sixwomanth*'` is empty; checks in 2.2 pass |
| D-B02 | T | `ui/src/components/Icon.tsx:3` | `import * as L` pulls in every icon → 1.34 MB main bundle and slower start | Explicit named imports in a typed `ICONS` record; `IconName = keyof typeof ICONS` | bundle < 750 kB minified before new features; tsc |
| D-B03 | T | `ui/src/core/ipc/mock.ts:1040-1049` | Stale version `0.1.4` | Import version from `package.json` through a Vite `define` | mock test |

### 4.2 Editing model

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-M01 | R | `edit.rs:1557` `is_attachable`, `:1561` `follow_main` | Audio tracks never follow. Trim A from 10 s to 6 s: video B moves to 6 s, its linked audio stays at 10 s → **A/V desync** | Linked partners always take the same delta as their partner, whatever the linkage flag. Unlinked audio starting within a main clip follows when linkage is on. See 5.6 | model tests M1–M4 in 5.6 |
| D-M02 | R | `edit.rs:847` `trim_clip` | Linked partner is not trimmed → desync | Linked trim, `unlinked: bool` escape (Alt) | same |
| D-M03 | R | `edit.rs:1241` `freeze` | Only the clip's own track is split and shifted; halves and audio share one link id | Split the linked group, insert silence for the freeze span, shift every unlocked ripple track, give each half pair its own link | same |
| D-M04 | T | `edit.rs:394` `SlipClip` | Partner is not slipped | Slip all members of the link by the same source delta, clamped by the tightest | same |
| D-M05 | R | `edit.rs:306` `split_clip` | Both halves keep `animation.in`/`out`/`combo` → intro and outro replay at every cut | Left keeps `in`, right keeps `out`; `loop` stays on both; `combo` stays on both only if its period is shorter than the half, else on the left | unit test |
| D-M06 | R | `edit.rs:741` `move_clips` | `(start+delta).max(0)` per clip → raw "edit would break invariants … overlap" error, or lost spacing | Clamp the **group** delta to `-min(start)` once | proptest: relative offsets preserved |
| D-M07 | R | `edit.rs:741` | Target track applies only to the primary clip's track | Apply a track *offset* per kind (5.6) | unit test, 3 tracks |
| D-M08 | R | `edit.rs:306`, `:266`, `:284`; `speed.rs` | A speed curve is flattened to a constant on split and re-normalised on trim → frames jump (source at the test point went 2.048→2.291 s, 4.911→4.078 s) | Add a curve *window* (5.7) | source time at 100 sample points unchanged ±1 frame |
| D-M09 | R | `edit.rs:1158` `explode_compound` | Trim window ignored: a compound trimmed to 4 s explodes to 10 s of clips | Trim each nested clip to the window with `trim_*_raw` | unit test |
| D-M10 | T | same | Compound transform, opacity, audio gain dropped silently | Compose position/scale/rotation/opacity/volume into children when children are unanimated; otherwise ask for confirmation listing what is lost | unit test + dialog |
| D-M11 | R | `edit.rs` `RemoveMedia` | Media used inside a compound → cryptic invariant error | Remove recursively; UI confirm counts nested uses | unit test |
| D-M12 | R | `undo.rs:142-180`; `app.rs` background jobs | Background `UpdateMedia`/`ImportMedia` during a gesture become part of the gesture's undo step; undo then drops the proxy or the import | Media facts (`status`, `proxy`, `info`, `stabilisation`) never enter undo patches; background changes are also applied to the live base (5.1) | model test |
| D-M13 | R | `undo.rs`, `project.rs:172` | Undoing a canvas change turns magnet back on, because flags live in the settings value | Undo/redo keep the current `settings.edit`. Compaction only when the command touched the main track or magnet was just enabled. "Main track gapless" is removed from `validate.rs` | model test |
| D-M14 | R | `app.rs:480` `rename_project` | `editor.replace` erases all undo history | Apply `Command::RenameProject`; keep the store rename for closed projects | app test |
| D-M15 | T | `edit.rs:1386` `replace_media` | Source in-point reset to 0; a multicam ref is kept and points at another group | Keep `source_in` when the new media is long enough, else clamp; clear `multicam`, `stabilize`, `beats`, `measured_lufs` | unit test |
| D-M16 | T | `edit.rs:1409` `paste_attributes` | Text style travels under the `effects` flag; text effects, crop-less stickers, captions, compound audio ignored; animation copied to clips shorter than it | Add `text_style` to `AttrMask`; cover every kind; clamp animation durations | table-driven test |
| D-M17 | T | `edit.rs:988` `delete_clips` | Ripple delete closes the gap only on the same track | Ripple scope of 5.6 | unit test |
| D-M18 | T | `edit.rs:628` `kf` Move | Time beyond the clip end is accepted → unreachable keyframe | Clamp to `[0, duration]` | unit test |
| D-M19 | T | `edit.rs:1628` `arrange_layers` | Every edit repacks overlay tracks, so "new track above" and manual lane choice are undone at once when a lower lane is free | Only pack clips the command itself placed with `TrackTarget::Auto`; never move clips with an explicit target | unit test |
| D-M20 | T | `edit.rs` `apply`: `EditError::Invalid("edit would break invariants: …")` | Users see UUIDs | New variant `EditError::Invariant(Vec<String>)`; UI shows one human sentence and logs the details; proptest that no public command returns `Invariant` for in-range input | proptest |
| D-M21 | T | `app.rs:1599` `stop_recording`, `:1803` `set_cover`; smart edits | One user action = 2 undo steps | `Command::Batch` | app test: undo once restores |
| D-M22 | T | `edit.rs:1510` transitions | A transition vanishes silently when clips stop touching | Return a notice in `ApplyResult.notices: Vec<String>`; show a toast "Transition removed" | unit test |

### 4.3 Text

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-T01 | R | `text.rs:637`, `:727` | `set_size(None, None)`: each line aligns to its own width, so **left/centre/right look identical** on multi-line text, Latin and Arabic | Two-pass layout (5.3). Old multi-line projects will now show the alignment they already store. That is an intended visual change | pixel test: short line's left edge differs per alignment |
| D-T02 | R | same | No wrapping: a 100-character line is 3395 px on a 1920 canvas; imported captions run off the frame | `wrap_width` (5.3) | layout tests |
| D-T03 | R | `renderer.rs:1438`, `text.rs:712` | Raster over 8192 px retries at half scale and finally disappears | Compute the largest scale that fits; never return `None` for non-blank text | 500-character test |
| D-T04 | R | `renderer.rs` `LayerSource::Text { content, style, anim, .. }`; UI `panels.tsx:1533` | Bubbles are offered but **never drawn** | Draw them (6.1-T9) | golden per bubble |
| D-T05 | T | `props.rs:628` | `valign` is stored and ignored | Honour it when a box height exists; hide it otherwise | layout test |
| D-T06 | R | `text.rs` effects | EDT, blur and compositing on the CPU for every colour, size or animation frame (34 ms) | GPU text effects (5.4) | bench in P2.8 |
| D-T07 | R | `Player.tsx:1163` | On-canvas editor is an opaque 96 % dark box in CSS fonts, 12–72 px clamp; the user does not see the real text while typing | Replace (5.3) | e2e + screenshot |
| D-T08 | R | `Player.tsx` `onKeyDown` | No `isComposing`/keyCode 229 check: Enter that confirms an IME candidate closes the editor. **IME input is broken** | Replace (5.3) | synthetic composition e2e; manual ibus test |
| D-T09 | R | same | Enter commits, Shift+Enter adds a line, Esc throws the text away, everything is selected on open and the click position is ignored | Interaction table in 5.3 | e2e |
| D-T10 | T | `Player.tsx` `openInlineText` | Captions cannot be edited on canvas; adding text does not start editing | Same editor for text and caption; "Add text" opens it | e2e |
| D-T11 | R | `panels.tsx:1356` `TextContentEditor` | A transaction stays open from focus to blur: autosave is blocked, one undo step for a whole session, blur by dialogs splits it | Live edit with idle commit (5.2) | e2e: `txnOpen` false after 1 s idle |
| D-T12 | T | `panels.tsx` presets | Applying a style preset overwrites font, size and alignment | Presets apply look only; Alt-click applies everything | unit test |
| D-T13 | T | `Player.tsx` `textMeasureCache` | Box is sized by a guess until IPC answers → gizmo jumps | Base sizes come from the layout answer; keep last exact size until the next one | e2e |

### 4.4 Player, gizmo, stickers and frames

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-P01 | T | `Player.tsx:698` `pickLayer` | Hit test uses `abs(x-pos) < abs(scale)`, i.e. a box as large as the canvas: the topmost text or sticker catches almost every click; each click awaits IPC | Local oriented-box hit test (5.5) | unit tests |
| D-P02 | T | same | Clicking empty canvas does not deselect; no multi-select; the press that selects cannot drag | 5.5 | e2e |
| D-P03 | T | `Player.tsx` `sendTransform` | Corner drag writes `{x:s, y:s}`: destroys non-uniform scale | Multiply both axes by the factor | unit test |
| D-P04 | T | `Player.tsx` `startDrag` | No edge handles, no Esc cancel, snaps only to canvas centre with a normalised (not pixel) threshold, no readout | 5.5 | e2e |
| D-P05 | R | `Player.tsx` `box()` | Sticker box assumed square; renderer keeps aspect (`fit_base_size`) → wrong box and handles for wide or tall stickers | Base size from backend (5.5) | unit test, 2:1 sticker |
| D-P06 | T | `box()` | Box disappears exactly at clip end, while playing, and for hidden reasons | Show at `start ≤ t ≤ end` when paused; while playing show outline of the selection without handles | e2e |
| D-P07 | R | `presenter.ts` `FrameRing.pick` | When paused it picks the newest frame with `pts ≤ UI clock`. If UI and engine positions differ, **edits render but the picture stays frozen** | Rule in 5.1.4 | ring unit tests |
| D-P08 | T | `actions.ts:495` `duplicate` | Moves only the UI playhead → triggers D-P07 | Paste at an explicit time; do not move the playhead | e2e |
| D-P09 | T | `Player.tsx` `maskOverlay`/`startMaskDrag` | Mask handles treat mask coordinates as canvas coordinates; for any layer that is scaled, moved or rotated the overlay is wrong | Map through the layer matrix; size by layer short side; rotation from pointer angle; draw heart, star, linear, mirror outlines | unit tests of the mapping |
| D-P10 | T | `Player.tsx` `onStageWheel` | Zoom is not anchored at the pointer; plain wheel does nothing | Anchor; two-finger/shift scroll pans when zoomed | unit test |
| D-P11 | T | `Player.tsx` motion path | Points only seek; they cannot be dragged | 6.1-S9 | e2e |
| D-P12 | T | `App.tsx:174` / `Player.tsx` | Nothing can be dropped on the player | 5.5 | e2e |
| D-P13 | T | `actions.ts:766`, `Timeline.tsx` `onDrop` `sticker` | Every sticker lands in the exact centre and stacks; the hovered track is ignored | Drop position; cascade by 4 % when a sticker of the same clip time is already centred; honour target track | e2e |
| D-P14 | S | `Player.tsx` `sampleEyedropper` | Samples the composited preview after effects, not the clip source | `sample_source_color(clip, uv, time)` in the backend, 5×5 mean of the source frame | test with a known image |
| D-P15 | S | `Player.tsx` `presentOnce` | `setStats` per frame causes reactive work when the overlay is hidden | Only when `ui.debugOverlay` | profile |
| D-P16 | T | `src-tauri/src/protocol.rs:34` | `p.bytes.clone()` copies each 1–3 MB packet | `Arc` → move when unique; otherwise one copy | bench |

### 4.5 Inspector

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-I01 | T | `Inspector.tsx` `clip()` | Edits only `ui.selection[0]` although several clips are selected | Multi-edit (5.8) | component test |
| D-I02 | T | `Slider.tsx` `onKey` | Every arrow press is its own undo step, and `AnimRow.live` stays set (no `onEnd`) → stale value shown afterwards | Key gesture: live edit committed 500 ms after the last key or on blur | component test |
| D-I03 | T | `NumberField.tsx:24` | Blur commits even when unchanged | Compare parsed value; no command if equal; Esc restores | component test |
| D-I04 | T | `panels.tsx:60` `align`, fit/fill buttons | Writes `.base` and ignores keyframes; text and stickers aligned as if they filled the canvas | Use `animCommand` and real base sizes | unit test |
| D-I05 | T | Inspector text tab | No opacity, blend, effects list, gradient or vertical alignment for text though the model has them | 5.8 and 6.1 | component tests |
| D-I06 | T | `Inspector.tsx` `tabsFor` compound | Compound clips show panels whose paths do not exist on them | Panels declare the paths they need; hide otherwise | table test over kinds |
| D-I07 | T | `AssetPanel.tsx:343` `PresetsList` | **Saved presets can only be deleted, never applied** | 6.3-W6 | e2e |
| D-I08 | T | media clip `filter` | A filter dropped on a clip cannot be tuned or removed in the inspector | Filter section with intensity and remove | component test |
| D-I09 | T | `panels.tsx:1303` `EffectStack` | Effects move only up, no duplicate, open row by index | Drag to reorder, stable ids by index+effect | component test |
| D-I10 | T | `props.ts` `kfState`, `toggleKeyframe` | Fixed 20 ms tolerance: at 60 fps two neighbouring frames match, at 24 fps fine | Half a project frame | unit test |
| D-I11 | S | `Controls.tsx:318` | Native colour input opens a GTK dialog; window blur commits the open transaction → many undo steps; no alpha | In-app picker (5.8) | manual + component test |
| D-I12 | T | `Inspector.tsx` `TransitionInspector.set` | Ease/type changes with a stale object under fast input | Patch from the live value | component test |

### 4.6 Timeline

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-L01 | R | `Timeline.tsx:212` `relayout`, `:1194` `<For each={layout()}>` | New objects on each zoom/scroll/edit → every header DOM node is destroyed and rebuilt; clicks and focus are lost, jank | `<For each={trackIds()}>` keyed by id; geometry in a store read inside `style` | e2e: node identity kept across 20 zoom steps |
| D-L02 | R | `Timeline.tsx` | **Esc does not cancel a drag** (clip still moved 1.6 s) | 5.6 | e2e |
| D-L03 | T | `overrides()` | No live feedback for slip, transition duration, magnet reflow, ripple, linked and grouped clips; multi-move ghosts on wrong tracks | Backend-computed preview layout (5.6) | e2e |
| D-L04 | T | `onMove` trim | No source-limit clamp shown, no tooltip, no picture of the trimmed frame; on locked tracks the drag starts and then fails | 5.6 | e2e |
| D-L05 | T | – | No edge auto-scroll while dragging or scrubbing | 5.6 | e2e |
| D-L06 | T | `onDown`/marquee | Shift+marquee replaces the selection; Ctrl-press on a selected clip deselects before a drag; middle button marquee-selects instead of panning | 5.6 table | e2e |
| D-L07 | T | `actions.ts:894` `zoom`; zoom slider | Buttons, keys and slider anchor at the left edge → content jumps away | Anchor at playhead if visible, else viewport centre | unit test |
| D-L08 | T | `onWheel` | `deltaMode` ignored → line-mode wheels scroll 3 px | Normalise (line 16 px, page = viewport) | unit test |
| D-L09 | T | `onMove` skimmer | "Preview axis" draws a line but shows no frame | Seek scrub to the skimmer time without moving the playhead; restore on leave | e2e |
| D-L10 | T | `onDrop` `text` | Dropping a text style adds plain default text named after the preset | Use the preset style and target track | e2e |
| D-L11 | T | `onDrop`, `onNativeDrop`, `AssetPanel.tsx:639` | Multi-item drops and templates make many undo steps | One `Batch` | e2e |
| D-L12 | T | `render.ts:565-600` | Filmstrip and waveform drawn forward at constant rate: wrong for reversed and curve clips | `sourceTimeAt(clip, local)` port with vectors shared with Rust | vector tests |
| D-L13 | T | `render.ts` `volumeDb.base`; `actions.ts:439` | Volume line and Volume ± ignore keyframes | Draw the envelope; Volume ± offsets all keys | unit tests |
| D-L14 | T | `render.ts` | Keyframe diamonds only when selected, not interactive; images have no thumbnail on the timeline | 6.2-L8; poster tile | e2e |
| D-L15 | T | context menu | "Separate audio" and "Extract audio" do the same | Extract = `extract_audio` file to media bin | e2e |
| D-L16 | T | `App.tsx:119` `contexts()` | Focus in the inspector removes the `timeline` context → Delete, Ctrl+B, arrows, V stop working until the timeline is clicked. (Traced; not run) | `timeline` commands stay active unless a text input has focus | keymap test |
| D-L17 | T | `Timeline.tsx` `candidates()` | Snap list rebuilt from all clips per pointer move | Build once per gesture, sorted, binary search | bench |
| D-L18 | T | selection | Select all and select left/right include clips on locked tracks | Filter | unit test |
| D-L19 | T | `actions.ts:459` `paste` | Links, groups and transitions are lost | `Command::PasteClips` in the model (5.6) | model test |
| D-L20 | T | – | Track reorder, marker edit/move/colour/delete, roll and `RemoveMarker` exist as commands but have no UI | 6.2 | e2e |

### 4.7 Audio

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-A01 | T | `cl-audio/src/mixer.rs` `mix_timeline` | Audio cuts hard under a video transition | Crossfade across the transition window (6.4-A1) | sample test: no step > −40 dB |
| D-A02 | T | `mixer.rs:199` `prefetch` | Compound clips are skipped → first play of a compound can be silent | Recurse with offset | test with a delayed source |
| D-A03 | T | `mixer.rs:117` `any_solo = false` | Placeholder; there is no solo | 6.4-A2 | mixer test |
| D-A04 | T | `app.rs:1541` `clip_audio_pcm` | Loudness and beats ignore speed and reverse → beat marks off, wrong LUFS span | Use `Mixer::clip_full` with unity gain | test at 2× |
| D-A05 | T | `mixer.rs:117-125` | A hidden video track still sounds and nothing in the UI says so | Keep; tooltip on the eye icon: "Hides the picture, not the sound" | – |

### 4.8 Export, files and safety

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-X01 | T | `ExportDialog.tsx:33`; `pipeline.rs:112` | Default folder is the literal string `~/Videos/Flickline/Exports`; `create_dir_all` makes a directory called `~` in the current directory. The stray `/home/sohaib/dev/Flickline/~/Videos` is the evidence. Exports land where users never look | Backend returns the real default (`get_app_paths`), remembers the last folder; backend expands a leading `~` and rejects relative folders | app test |
| D-X02 | T | `pipeline.rs:93`, `:376`, `:148` | `ffmpeg -y` writes straight to the final path and `Child::abort` deletes it: **exporting over an existing file and cancelling destroys the old file** | Encode to `.<name>.<pid>.partial.<ext>` in the same folder, then rename (Windows: replace); ask before overwriting; refuse a path equal to any project media | export tests |
| D-X03 | T | `pipeline.rs:93` `output_path` | Name is not sanitised: a project called `A/B` cannot export; `:` and reserved names fail on Windows | `sanitize_file_name()` shared with `export_frame` | unit test |
| D-X04 | T | `ExportDialog.tsx:84`, `ExtraDialogs.tsx:113`, `app.rs:1500` | Dialog thumbnails call `exportFrame`, which writes a full-size PNG into the Exports folder **each time** and returns a path the WebView cannot load | `preview_frame(time, max_width)` returning PNG bytes over `cl-media://` | test: folder unchanged |
| D-X05 | T | `ExportDialog.tsx:80` | `hwEncode: true` hard-coded; the setting is ignored | Read settings; show the chosen encoder | component test |
| D-X06 | T | `ExportDialog.tsx`, `pipeline.rs:389` | Impossible codec/container pairs can be chosen; Opus/WAV/FLAC in MP4 silently become AAC; unlisted project fps silently becomes 30 | One Rust compatibility table exposed to the UI; project fps always listed | table test |
| D-X07 | T | `app.rs:1457` `run_export` | Export holds the preview renderer lock; the app cannot be used, and closing the dialog cancels | Own renderer and queue (6.5-E1) | app test: preview frame while exporting |
| D-X08 | T | `encoder.rs:42` `probe` | No AMF, QSV, MediaFoundation: Windows on AMD/Intel always encodes in software | Add `*_amf`, `*_qsv`, `*_mf` | args tests; manual on Windows |
| D-X09 | T | `app.rs:1803` `set_cover` | Any image is copied to `cover.png` without conversion, before it is validated | Decode, scale, encode PNG, then replace | app test |
| D-X10 | T | `app.rs:905` `run_proxy` | Cancel does not stop FFmpeg; it only discards the result; jobs are unbounded | Pass the cancel flag into `proxy::generate`; job pool with 1 decode-heavy worker | app test |
| D-X11 | T | `app.rs:637` `import_media` | One thread per file: importing a folder of 500 files spawns 500 `ffprobe` | Pool of 4, progress event, cancel | test with 200 files |
| D-X12 | T | `app.rs:1790` `clear_cache` | Deletes proxies and thumbs still referenced; proxy paths stay in the project | Clear unreferenced only, or reset proxy state and requeue | app test |
| D-X13 | T | `app.rs:496`, `store.rs:278` | Delete project is permanent `remove_dir_all` | Move to `<root>/.trash/<id>-<ms>`; restore and empty in Home; purge after 30 days | store test |
| D-X14 | T | `app.rs:1672`, `:1712` | Importing a LUT or sticker with the same name overwrites the old one used by other projects; there is no delete | Suffix `-2`, reuse when bytes are equal; delete command | app test |
| D-X15 | T | `app.rs:329` | Missing status is only set on open, and a returned file is never set back to OK | Recompute both ways on open, on window focus (throttled 5 s) and before export | app test |

### 4.9 Application and settings

| ID | St | Where | Cause → effect | Fix | Test |
|---|---|---|---|---|---|
| D-S01 | T | `App.tsx:155` | `p.startsWith('/')` filters out every Windows path → **OS file drop never works on Windows** | Accept `/`, `X:\`, `\\`; reject URLs | unit test |
| D-S02 | T | `actions.ts:158` `importMedia` | After import the UI loads a snapshot with a guessed revision and clears undo labels | Backend returns `ApplyResult` with the import; snapshot carries its rev and labels | contract test |
| D-S03 | T | `project.ts:75` `loadSnapshot` | Undo/redo labels null after any resync → Undo button looks disabled | `ProjectSnapshot { project, rev, undoLabel, redoLabel }` | store test |
| D-S04 | T | `actions.ts:234` `playRange` | Loop range stays active after the range is cleared or playback stops | Reset loop on pause/clear | test |
| D-S05 | T | `CaptionsTab.tsx:132` `splitAt` | `cut` is not frame-snapped but `edit.rs:960` snaps it, so `x.start === cut` normally finds nothing: **the right half keeps the whole text**. Up to 3 undo steps | `Command::SplitCaption { id, char_index }` in the model | model test |
| D-S13 | T | `AssetPanel.tsx:639` `addTemplate` | Template layers go through 3 commands each, move the playhead, and start at the *selected clip's* start | One `InsertClips` batch at the playhead, grouped | e2e |
| D-S06 | T | `SettingsDialog.tsx:87` | Draft location shows and can save a literal `~` path | Real path, folder picker, absolute-path validation | test |
| D-S07 | T | `SettingsDialog.tsx:142` | GPU adapter is free text | Select filled from `list_adapters` | component test |
| D-S08 | T | project settings dialog | Accepts NaN, always switches preset to custom | Validate; keep preset when size matches | component test |
| D-S09 | T | Home | "New project" named by count → duplicates after deletes | First free "Project N" | test |
| D-S10 | T | `settings.rs`, `project.rs:172` | **Settings that do nothing**: autosave interval (scheduler always uses its constants), cache limit, preview quality default, project `proxyMode` (existing proxies are always used), `copyMedia`, `colorSpace`, `sampleRate`, language | Implement autosave, cache limit (LRU purge), preview quality, proxy mode, copy media, language; remove colour space and sample rate from the UI | one test each |
| D-S11 | T | `src-tauri/src/commands.rs:84-112` | Edits run on the main thread: 9 ms applies on big projects stall the window | Make edit commands `async` on one dedicated edit worker that preserves order | latency harness |
| D-S12 | T | `ui/src/core/i18n.ts` | Only `en.json` (50 keys); most strings are hard-coded; no RTL layout | Phase 10 | lint rule |

---

## 5. Interaction and architecture redesign

These designs are binding: the phases refer to them. Where they fix names, use those names.

### 5.1 Live edits: a preview path that is separate from the committed edit

**Problem.** Today a drag is a stream of real edits inside a transaction. Each step bumps the revision,
diffs, patches the store, blocks autosave and can be mixed with background changes.

**Principle.** While a gesture runs, the committed project does not change. The backend renders
*base project + current gesture commands*. The UI draws its own immediate feedback from local overrides.
On release exactly one command is committed.

#### 5.1.1 Model: `crates/cl-model/src/live.rs`

```rust
pub struct LiveSession { pub id: u32, base: Arc<Project>, last_seq: u32, commands: Vec<Command>, view: Arc<Project> }
pub struct LiveUpdate { pub placements: Vec<ClipPlacement>, pub notices: Vec<String> }
pub struct ClipPlacement { pub id: ClipId, pub track: TrackId, pub start: Time, pub duration: Time }

impl LiveSession {
    pub fn new(id: u32, base: Arc<Project>) -> Self;
    /// `commands` always describe the WHOLE gesture relative to `base` (absolute, never incremental).
    /// Stale `seq` (<= last_seq) is ignored. On error the previous view is kept.
    pub fn update(&mut self, seq: u32, commands: Vec<Command>, want_layout: bool) -> Result<Option<LiveUpdate>, EditError>;
    /// A background media change arrived: replace the base and re-apply the last commands.
    pub fn rebase(&mut self, base: Arc<Project>);
    pub fn view(&self) -> &Arc<Project>;
}
```

`update` clones `base`, runs the commands through a new `edit::apply_uncommitted(&mut Project, &[Command])`
(exec + normalise + validate, **no diff**), and stores the result. Cost on 1000 clips is below the measured
0.58 ms of a full apply. `placements` lists only clips whose track, start or duration differ from `base`,
plus clips that are new.

#### 5.1.2 Backend

- `Session` in `app.rs` gains `live: Option<LiveSession>` and `last_closed_live: u32`.
- `publish_inner` publishes `live.view()` if there is one, else the snapshot. Export, autosave, save and
  `evaluate_frame` always use the committed snapshot.
- New methods and Tauri commands:

```rust
live_update(id: u32, seq: u32, commands: Vec<Command>, want_layout: bool, preview_time: Option<Time>) -> LiveReply
live_commit(id: u32, label: String, commands: Vec<Command>) -> ApplyResult   // one Batch, one undo entry; empty/no-op → rev unchanged, no entry
live_cancel(id: u32) -> ()
struct LiveReply { seq: u32, superseded: bool, placements: Vec<ClipPlacement>, error: Option<String> }
```

- The first `live_update` with an unknown, larger id opens the session (no separate begin, one round trip
  less). Updates with `id <= last_closed_live` are ignored: a late update can never resurrect a gesture.
- `applyResult` in the UI must accept an unchanged `rev` with no changes as success (no-op commit).
- `preview_time` renders another frame than the playhead (trim edge, skimmer) without moving the playhead.
- **Edit worker.** One thread owns all model work: `apply`, `undo`, `redo`, `live_*`, transactions and
  background `UpdateMedia`. Tauri commands become `async` and await a oneshot reply, so the main thread is
  never blocked (D-S11). The queue is FIFO, except that a queued `live_update` is replaced by a newer one
  with the same id (`superseded: true`). `edit_inner` must stop cloning the project twice: keep
  `Editor.project` as `Arc<Project>`, mutate a clone, and share that `Arc` as snapshot and undo base.
- Keep `begin/commit/rollback_transaction` working for compatibility and tests; no UI code uses them after
  Phase 5.

#### 5.1.3 UI: `ui/src/core/live.ts`

```ts
export interface LiveEdit {
  readonly id: number;
  /** Full replacement of the gesture's commands; overrides are drawn in the same animation frame. */
  update(commands: Command[], opts?: { overrides?: Overrides; layout?: boolean; previewTime?: number }): void;
  commit(commands?: Command[]): Promise<boolean>;   // resolves after the store holds the result
  cancel(): void;
}
export type Overrides = Record<ClipId, Record<string /* dotted path */, unknown>>;
export function beginLive(label: string): LiveEdit;      // finishes any other open live edit first
export const live: Store<{ id: number | null; overrides: Overrides; placements: Record<ClipId, ClipPlacement> }>;
export function liveValue<T>(clip: Clip, path: string): T | undefined;  // override ?? stored
export function animCommand(clip: Clip, path: string, value: number | Vec2, t: number): Command; // keyframe or base
```

Rules:

1. At most one `live_update` in flight and one pending; the pending one is overwritten by newer values.
   Send immediately when idle; do not wait for `requestAnimationFrame`.
2. `t` for keyframed properties is captured at gesture start, not read again while dragging.
3. `commit` goes through the `serial` FIFO; overrides and placements are cleared in the same Solid `batch`
   that applies the `ApplyResult`, so nothing flashes back.
4. `Esc` anywhere calls `cancel()` on the open live edit and is consumed. Window blur **commits** text edits
   and **cancels** pointer drags.
5. Undo/redo/any `run()` first commits an open live edit.
6. A failed commit clears the overrides and shows one toast.
7. `rafThrottle` and `gesture()` in `rows.tsx` are re-implemented on `beginLive`, then removed.

The mock backend gets the same semantics by exposing `LiveSession` from `cl-wasm`
(`live_update/live_commit/live_cancel`).

#### 5.1.4 Frames

- `Msg::Project(Arc<Project>, live_seq: u32)`; the worker writes the last applied live seq in the packet's
  reserved u32 at offset 44 (0 = committed). `decodePacket` exposes `liveSeq`, `paused`, `scrub`.
- `FrameRing.pick(clock, playing)` rule for the paused case (fixes D-P07): take the frame with the highest
  `seq`; if it has `PAUSED` or `SCRUB`, show it; otherwise (look-ahead frames left from playback) show the
  newest with `pts ≤ clock + 1`.
- *Interactive resolution.* During a live edit or scrub, if the median input→draw latency of the last 20
  steps exceeds 25 ms, render at half panel resolution (never below 640 px wide), and send a full-size frame
  120 ms after the last update. The switch is made in the playback worker (`Msg::Interactive(bool)`).
- Transport: send the packet without the extra clone (D-P16). Measure with `scripts/bench-transport.py`
  before considering anything else; the custom scheme at ≤ 720p already takes 5 ms p50.
- In-app latency meter: `ui/src/core/latency.ts` stores `performance.now()` per live seq and reads it on
  draw; shown in the performance overlay and exported to the harness.

### 5.2 Undo grouping

| Action | Undo step |
|---|---|
| Any drag (slider, gizmo, timeline, colour picker, keyframe) | one per press…release |
| Arrow-key change on slider/number field/gizmo/clip nudge | one per burst; commit after 500 ms idle, on blur or another action |
| Typing | commit after 1 s idle, or when a word boundary is followed by a pause of 300 ms, on paste, on style change, on blur, on finish |
| IME composition | never split; commit at the earliest on `compositionend` |
| Multi-item drop, template, paste, import with placement, recording, cover | one |
| Media facts (proxy ready, probe, stabilisation, status) | none, ever |
| View state: selection, zoom, snapping, magnet and linkage flags, track height | none |

After undo/redo: select the clips that changed if they exist; if all changes lie off-screen, scroll the
timeline to them; never move the playhead.

### 5.3 Text: layout engine, canvas editor, controls

#### 5.3.1 Model

Add to `TextStyle` (all `#[serde(default)]`, skipped when default):

```rust
pub wrap_width: Option<f32>,        // fraction of canvas width at scale 1; None = no wrapping
pub box_height: Option<f32>,        // fraction of canvas height; enables valign
pub gradient_angle: f32,            // degrees, 90 = today's vertical gradient (default 90)
pub gradient_stops: Vec<GradientStop>, // empty = legacy `color`→`gradient`; GradientStop { pos: f32, color: Color }
pub curve: f32,                     // -100..100 arc bend, 0 = straight
pub direction: TextDirection,       // Auto | Ltr | Rtl  (paragraph base direction)
pub orientation: TextOrientation,   // Horizontal | Stacked
pub stroke2: StrokeStyle,           // outer second stroke
pub text_opacity: f32,              // fill alpha, 1.0
```

Add to `TextClip` and `CaptionClip`: `spans: Vec<TextSpan>` where
`TextSpan { start: u32, end: u32, style: SpanStyle }`, indices are **Unicode scalar** offsets, and
`SpanStyle { color, font_family, font_scale, bold, italic, underline, background }` are all `Option`.
`normalize_spans(content_len, &mut Vec<TextSpan>)` sorts, clips, splits overlaps (later wins) and merges
equal neighbours; call it from `set_clip_props`. Add `strikethrough: bool` to `TextStyle` and `SpanStyle`.

Defaults: existing `Text` clips have `wrap_width: None` and look as before (apart from D-T01). A `Caption`
with `None` is treated as `0.9` at evaluation, because without it long captions are unreadable anyway.
Texts created by the new UI get `Some(0.9)`; captions `Some(0.86)`.

#### 5.3.2 Shaping and layout (`crates/cl-render/src/text/`)

Split `text.rs` into `fonts.rs`, `layout.rs`, `raster_cpu.rs`, `mod.rs`. One function shapes for measuring,
layout and drawing, so they can never disagree:

```rust
pub struct TextInput<'a> { content: &'a str, style: &'a TextStyle, spans: &'a [TextSpan], canvas: (f32, f32) }
pub struct TextLayout {          // canvas pixels at scale 1; origin = centre of the content box, y down
    pub width: f32, pub height: f32,        // content box: the gizmo box
    pub ink_margin: f32,                    // how far effects reach outside it
    pub lines: Vec<LineBox>, pub missing_glyphs: bool,
}
pub struct LineBox { start: u32, end: u32, x: f32, y: f32, w: f32, h: f32, baseline: f32, rtl: bool, hard_break: bool, clusters: Vec<ClusterBox> }
pub struct ClusterBox { start: u32, end: u32, x: f32, w: f32, rtl: bool }   // UTF-16 offsets into the SOURCE content
pub fn layout(input: &TextInput) -> TextLayout;
```

- Pass 1: `Wrap::None`, no width → `max_line_w`. Pass 2: `Wrap::WordOrGlyph` when `wrap_width` is set,
  else `Wrap::None`, with `set_size(Some(box_w), None)`, `box_w = wrap_width*canvas_w` or `max_line_w`, so
  `Align` works. With wrapping, shrink the content box to the widest actual line but keep alignment inside
  the wrap box.
- `case` (upper/lower/title) can change string length. Build a source↔display index map per cluster; the
  layout API always speaks source offsets.
- Font size, letter spacing and wrap are in reference pixels (canvas short side = 1080), as now.
- Direction `Auto` uses the first strong character per paragraph. `Align::Left/Right` stay physical
  directions. Ligature clusters (Arabic lam-alef) subdivide the advance evenly for caret positions.
- Backend method `text_layout(content, style, spans, canvasW, canvasH) -> TextLayout`, LRU of 256 by hash.
  It replaces `measure_text`. The mock approximates with Canvas2D `measureText` plus simple word wrap.
- Fix `renderer.rs::text_source` so its placement uses the content box centre plus symmetric ink margin.

#### 5.3.3 The canvas text editor (`ui/src/features/player/TextEditor.tsx`, `ui/src/core/textEditModel.ts`)

The engine draws the text, always. The editor contributes only caret, selection and input:

- A real `<textarea>` (`wrap="off"`, `spellcheck=false`, `autocapitalize=off`, `dir="auto"`) is placed at
  the caret position with the line's on-screen height, `opacity: 0`, 2 px wide, `pointer-events: none`. It
  owns focus, IME, clipboard, dead keys and the platform's word deletion; being at the caret puts the IME
  candidate window in the right place on GTK and Windows.
- Caret and selection rectangles are SVG inside the gizmo's transformed group, computed from `TextLayout`,
  so they follow rotation, scale and curve. Caret blinks at 530 ms and is solid while typing. Bidi: draw
  the caret at the edge given by the cluster's direction, and split selection into visual runs.
- On `input`: update the local `{content, spans, selStart, selEnd}`; request `text_layout`; call
  `live.update([setClipProps …])`. Until the new layout arrives (1–2 ms) the caret is advanced by an
  estimate from the previous layout. While typing the caret must never jump back.
- Ignore every key when `e.isComposing || e.keyCode === 229`. Composition text is part of the live content
  and is underlined by the overlay. Commit is not allowed during composition.
- Keep spans in step with edits: `shiftSpans(spans, at, removed, inserted)`; text typed inside or at the end
  of a span inherits it.

| Input | Behaviour |
|---|---|
| Double-click text or caption; Enter or F2 with one selected; "Add text"; Ctrl+T | open editor |
| Open by double-click | caret at the clicked position, nothing selected |
| Open right after adding | all text selected, so typing replaces the placeholder |
| Click, drag, Shift+click, double, triple click | caret, range, extend, word, line |
| Left/Right, Ctrl+Left/Right, Backspace, Delete, Ctrl+A/C/X/V | native textarea behaviour |
| Up/Down, Home/End, Ctrl+Home/End (with Shift) | computed from `TextLayout`, keep preferred x |
| Enter | new line |
| Ctrl+Enter, Esc, click outside | finish and keep the text |
| Esc again | deselect clip |
| Ctrl+Z / Ctrl+Shift+Z | app undo/redo; editor stays open, content and caret refreshed |
| Ctrl+B / I / U | toggle on the selection, or on all when nothing is selected. App shortcuts Ctrl+B (split) etc. are suspended while editing |
| Empty text on finish | delete the clip if it was created in this session, else keep previous text |
| Space, J/K/L, I/O… | type characters; they never reach app shortcuts |
| Playback start, selection change, undo to before creation, clip deleted | finish cleanly |

Drag the box border (or hold Alt inside) to move while editing; left/right handles change the wrap width.

#### 5.3.4 Text inspector

The textarea in the inspector and the canvas editor are two views on the same `textEditModel` instance;
only the focused one holds the caret. Style rows apply to the canvas selection when there is a range,
otherwise to the clip and clear conflicting span fields. Layout: content; preset strip; font, size with
steppers 1/10, B I U S; case; colour (solid/gradient, alpha); alignment 3×3; spacing; box width "Auto/Fixed";
stroke, second stroke, background, shadow, glow, bubble, curve; then transform, opacity, blend, animation,
effects. Buttons: "Apply style to all captions on this track", "Save style", "Reset style".

### 5.4 GPU text effects (`crates/cl-render/src/text/gpu.rs`, `shaders/text_*.wgsl`)

Replaces per-frame CPU effect work; the CPU rasteriser stays as test oracle and fallback.

1. **Glyph atlas.** swash coverage per `(font_id, glyph_id, px_size, subpixel bin, faux bold)` in an R8
   atlas (2048², up to 4 pages, LRU); colour glyphs in an RGBA8 atlas. Glyph pixel size is quantised to
   quarter octaves as today. Typing one character rasterises one glyph.
2. **Coverage pass.** Instanced quads into R8 coverage with `Max` blend (no seams in joined Arabic letters)
   and a premultiplied colour layer. Per-glyph animation (typewriter, rise, pop, wave, spread) becomes
   instance offset/alpha/scale. Curved text bends the quad's corners on the arc, so neighbours stay joined.
3. **Distance field.** Jump flooding in `Rg16Float`, only when a stroke, glow or soft shadow is on, radius
   limited to the effect extent. Cache by `(layout hash, animation glyph state, scale)`.
4. **Composite pass.** One shader: shadow, glow, background box, bubble, outer stroke, stroke, fill (solid
   or gradient, with per-glyph span colour), underline, strikethrough. Colours, widths and opacities are
   uniforms, so changing them costs no raster work.

Acceptance: mean absolute difference to the CPU result ≤ 2/255 on the existing goldens, and ≤ 3 ms render
for the 160 px styled case. If the adapter lacks a needed format, fall back to CPU and log once.

### 5.5 Canvas manipulation of stickers, media and text

**Scene, computed locally.** `ui/src/core/scene.ts`:

```ts
interface SceneLayer { clip: ClipState; z: number; cx: number; cy: number; w: number; h: number; rot: number; locked: boolean }
function sceneAt(t: number): SceneLayer[]        // visible, enabled, top first; uses liveValue()
function hitLayers(scene: SceneLayer[], p: Vec2): SceneLayer[]   // inverse-rotated box, 6 px tolerance for tiny layers
```

Base sizes come from the backend once per content: `base_sizes(clip_ids) -> [(id, w, h)]` (media display
size + crop, decoded sticker size via `fit_base_size`, text layout). Cache by content key; keep the last
value until a new one arrives. No IPC happens on click.

**Pointer behaviour**

| Input | Behaviour |
|---|---|
| Hover | thin outline on the layer that a click would select |
| Press on a layer | selects it at once and a drag ≥ 3 px moves it in the same press. If the press is inside the current selection, the selection moves |
| Click again at the same point (< 4 px, > 350 ms apart) or Alt+click | selects the next layer below |
| Shift/Ctrl+click | toggle in selection |
| Press on empty canvas | deselect; drag = marquee |
| Corner handle | uniform scale around the centre, `scale *= factor` on both axes. Shift: anchor at the opposite corner |
| Edge handle | text: wrap width; others: one axis, sets `uniformScale=false` |
| Rotate handle | snap within 3° to multiples of 45°; Shift: 15° steps; Ctrl: free |
| Move | Shift: lock axis; Ctrl: no snapping; Alt: duplicate and drag the copy |
| Arrows / Shift+arrows | 1 / 10 canvas px |
| Delete, Ctrl+C/X/V/D, `[`/`]` with Ctrl | delete, clipboard, send one layer back/front |
| Esc | cancel gesture, else leave text editing, else deselect |
| Right-click | canvas menu: edit, duplicate, order, align, fit, fill, reset transform, crop, delete |
| Ctrl+wheel | zoom at pointer; Space-drag/middle-drag pan |

Multi-selection shows one group box: move adds the same delta; scale and rotate act around the group centre
(position, scale, rotation per clip) and commit as one batch.

**Smart guides.** Candidates: canvas edges, centre, thirds when the grid is on, safe zones when shown, and
the edges and centres of other visible layers. Threshold 6 *screen* px per axis with 9 px release
hysteresis. Draw the guide line across both objects. Gather candidates once at gesture start.
HUD near the pointer: `X, Y` px, `W×H` and %, or `°`.

**Smoothness rules.** Handles have ≥ 12 px hit radius (visible 5 px). The box is drawn from the local
override in the same frame as the pointer event, using `getCoalescedEvents()`' last event. Box and picture
may differ by at most the frame latency; on release the box must not move. Gestures write through
`beginLive`.

**Dragging from the panels.** Replace HTML5 drag and drop for in-app items by a pointer-based controller
`ui/src/core/dnd.ts`; HTML5 DnD in WebKitGTK blocks pointer events and often loses `dragleave`/`drop`
(the current code works around it with timers).

```ts
interface DropZone { el: HTMLElement; over(p: DragPayload, e: PointerEvent): void; leave(): void; drop(p: DragPayload, e: PointerEvent): void }
type DragPayload = { kind: 'media'|'sfx'|'sticker'|'text'|'template'|'shape'|'effect'|'filter'|'transition'|'preset'; id: string; ids?: string[] }
function startDrag(payload: DragPayload, ghost: HTMLElement, e: PointerEvent): void   // starts after 4 px, Esc cancels
function registerZone(z: DropZone): () => void
```

Over the player the real layer is shown under the pointer through a live `InsertClips`, with guides. Over
the timeline the exact insertion result is shown (5.6). Files from the OS stay on the native Tauri event.
Clicking an item inserts it at the playhead, centred, cascading if occupied, and selects it.

### 5.6 Timeline

#### Editing rules in the model

- **Linked clips.** Clips with the same `link` are trimmed, slipped, moved, split, speed-changed, deleted and
  frozen together. Every such command gets `unlinked: bool` (default false); the UI sets it with Alt. A
  pair that is out of sync shows a red offset badge "+3 f" and menu entries "Move into sync" / "Slip into sync".
- **Ripple scope.** When the main track's clips shift by `d` from time `T`: linked partners shift by `d`;
  with linkage on, unlinked clips on unlocked tracks (all kinds, audio included) whose start lies inside a
  shifted clip shift with it. Ripple on a non-main track affects that track plus linked partners. If a
  followed clip collides, it is relocated to a free track, never dropped. "Trim ripple" closes or opens the
  same span on all unlocked tracks only when the new flag `EditFlags.ripple_all` is on.
- **Group moves** clamp the shared delta. Track change is a lane offset within the same kind; missing lanes
  are created.
- **Place mode** on `InsertClips`, `MoveClips`, `PasteClips`: `PlaceMode { Auto, Insert, Overwrite, Replace }`,
  default `Auto` (today's relocation). `Overwrite` trims, splits or deletes what lies underneath; `Insert`
  splits at the point and pushes later clips of that track and linked partners.
- **Clipboard.** `PasteClips { at, clips, tracks, groups, transitions, mode }`: new ids, remapped links and
  groups, relative lanes kept, transitions kept when both sides are included.
- Required regression tests (`edit/tests.rs`): M1 trim A 10→6 s with magnet keeps B video/audio equal;
  M2 same with locked audio track (partner cannot move → command refuses with a clear message);
  M3 freeze inside a linked clip keeps sync before and after; M4 proptest: for random sequences of split,
  trim, slip, move, ripple delete, speed and freeze without `unlinked`, every linked pair has equal
  `(start, duration, source_in, speed)`.

#### Gesture engine

Move pointer logic out of `Timeline.tsx` into `ui/src/features/timeline/gestures/` with one file per tool
(`scrub, move, trim, roll, slip, slide, fade, volume, transition, marquee, keyframe, marker, range`):

```ts
interface Gesture { cursor: string; move(p: PointerInfo): void; key(e: KeyboardEvent): boolean; end(): void; cancel(): void; draw?(ctx, view): void }
```

- The dragged clips follow the raw pointer in the same frame. The *result* comes from
  `live.update(cmds, { layout: true })`: `placements` place all other clips, so the preview shows magnet
  reflow, ripple, links, groups and relocation exactly as they will be committed. Other clips glide to new
  places in 90 ms (respect `prefers-reduced-motion`).
- Snapping: sorted candidate array built at gesture start (0, playhead, clip edges, markers, beats, in/out,
  keyframes of the dragged clip), binary search, 8 px threshold, 12 px release. Ctrl disables. Guide line
  shows with the snapped-to label.
- Trim, roll and slip show the edge frame in the player through `previewTime` (roll: both frames side by
  side; slip: first and last frame). HUD: new time, delta, duration. Hitting a source limit draws a red edge.
- Auto-scroll: within 48 px of an edge, speed grows to 1200 px/s; the gesture keeps updating without
  pointer movement. Vertical 24 px.
- Esc cancels every gesture. Nothing is committed on `pointercancel` or lost capture.
- Locked tracks: hover shows a lock cursor and no gesture starts.

| Input | Behaviour |
|---|---|
| Click clip | select. Playhead moves only when the click is on empty space or the ruler (setting `timeline.clickMovesPlayhead`, default **on** to keep today's habit) |
| Ctrl/Shift+click | toggle / extend range on the track. Ctrl+press on a selected clip deselects on *release*, so it can still be dragged |
| Drag empty area | marquee; Shift adds, Ctrl toggles |
| Middle-drag, Space+drag | pan |
| Wheel; Shift+wheel; Ctrl+wheel; Alt+wheel over header | vertical; horizontal; zoom at pointer; track height |
| Drag clip; Alt+drag; Ctrl held | move; duplicate; no snapping |
| Drag onto an existing clip | per the place-mode button in the toolbar (Normal, Insert, Overwrite); Shift held: insert; Shift+Alt held: overwrite |
| Drag edge; Alt | linked trim; trim only this member (J/L cut) |
| Tools: `A` select, `B` razor, `R` ripple trim, `T` roll, `Y` slip, `U` slide, `H` hand | single-key, shown in the toolbar |
| Double-click clip | text/caption: edit; compound: open; media: open in source monitor |

#### Rendering

- Headers: `<For each={trackIds()}>` (D-L01). `layoutTracks` returns a map keyed by id with per-track height.
- Keep the three canvases; never repaint content for playhead or hover changes. Paint budget 4 ms.
- Source mapping `sourceTimeAt` in `ui/src/core/speed.ts`, a port of `speed.rs`, checked by shared JSON
  vectors in `ui/tests/vectors/` like the existing easing vectors.
- Filmstrip: pick the finest available level for the zoom; draw the nearest coarser one until loaded.

### 5.7 Speed curves that survive cutting

`Speed::Curve` gains `#[serde(default = "full")] window: [f64; 2]` (`[0,1]`): the part of the curve that the
clip covers. With `I` the integral of the curve, source offset at output progress `p` is
`dur / (w1-w0) * (I(w0 + p*(w1-w0)) - I(w0))`, and mean rate is `(I(w1)-I(w0))/(w1-w0)`. Split divides the
window at the split progress. Trimming inside the window shrinks it; extending past `[0,1]` holds the end rate.
"Edit curve" on a windowed clip shows the whole curve with the unused part dimmed. Projects without the
field behave as today. Precompute `SpeedCurve` once per evaluation, not per call.

### 5.8 Inspector and controls

- **Multi-edit.** `selection()` drives panels. A row shows the value if all agree, else "Mixed". Editing sets
  the absolute value on all; dragging a numeric label applies the same *delta*. One batch, one undo step.
  Panels show only for properties that every selected clip has.
- **Primitives** (`ui/src/components/`), all built on `beginLive`: `Slider` (double-click resets, Shift = fine,
  wheel only when focused), `NumberField` (drag label to scrub, arrows 1 / Shift 10 / Alt 0.1, math
  expressions `100/3`, Enter commits, Esc restores, no commit when unchanged), `ColorPicker` (popover with SV
  square, hue, alpha, hex, RGB, recents, project swatches, eyedropper on the canvas), `Select` with type-ahead,
  `AngleDial`, `Vec2Field`, `Toggle`. Everything keyboard-operable with visible focus.
- Colour storage is linear `Color`; keep `hexOf`/`colorOf` conversions and add alpha to `ColorRow`.
- Property rows get a context menu: copy value, paste value, copy keyframes, paste keyframes, reset, clear
  keyframes.
- While playing, inspector values of keyframed properties update at most 15 times per second.
- Shortcut focus rule: the `timeline` context is active whenever a project is open, no dialog is open and the
  active element is not `input`, `textarea`, `select` or `contenteditable`. Sliders handle only arrows, Home
  and End, and let everything else through.

### 5.9 Project file compatibility

- Bump `SCHEMA_VERSION` to 2 in the first task that writes a new persisted field (P2.1), because v0.1.5 would
  silently drop unknown fields on save. `migrate_1_to_2` only sets the number. Add fixture
  `crates/cl-project-io/tests/fixtures/project_v1.json`, exported by v0.1.5 with every clip kind, and test that
  it opens and evaluates to the same `FrameEval` at 20 times (excluding documented changes).
- Before the first save after a migration, copy the original to `project.v1.json` beside the file, once.
- Every new field: `#[serde(default)]`, plus `skip_serializing_if` when default. New `ClipKind`/`TrackKind`
  variants are allowed after the bump. Later phases do not bump again unless a field changes meaning.
- Do not add invariants that v1 files can violate; repair in `migrate` instead of rejecting.

---

## 6. Features to add

Each was checked against the code and is absent, or present only as a model command or dead control. The
comparison set is CapCut desktop plus the everyday tools of Premiere, Resolve and Final Cut. (CapCut's
timeline magnet, snapping, linkage and preview axis, keyframes, masks, blend modes and speed curves were
confirmed on public pages; the rest of its feature set is from general knowledge.)

Common requirements for all features, not repeated below: undoable as one step; survives save, reopen,
duplicate, copy/paste, split and compound; works in preview, export and still frame; works in the mock where
the mock can show it; has a command id in `ui/src/core/commands/defs.ts` when it is an action; strings go
through `t()`.

### 6.1 Text, stickers and canvas

**T1 On-canvas WYSIWYG editing, wrapping, real alignment.** Sections 5.3.1–5.3.3.

**T2 Rich text spans.** Model in 5.3.1. Shaping uses `Buffer::set_rich_text`. UI: selection + any style row.
Edge cases: split clip keeps spans; find/replace shifts spans; case change keeps source offsets; importing
SRT maps `<b> <i> <u> <font color>` to spans, exporting SRT/VTT writes `<b><i><u>` only. Test: span remap
proptest against a naive per-character model.

**T3 Text controls.** Gradient with angle and up to 5 stops, second stroke, strikethrough, fill opacity,
vertical alignment, box width/height, direction, text layer opacity, blend mode, effects stack. The render
side of opacity, blend and effects already exists for text.

**T4 Curved text.** `curve` −100…100 maps to an arc of ±360° at the baseline; 0 is straight. Multi-line: lines
are concentric. Handles: a drag dot above the box. Editing caret follows the arc. Test: golden at −50, 50, 100.

**T5 Stacked (vertical) text.** One cluster per row, columns right-to-left for CJK, left-to-right otherwise.
Joined scripts (Arabic, Syriac, Devanagari…) are not stacked: the line is rotated by 90° instead. Say so in the
tooltip.

**T6 My text styles and templates.** Global library in `<data>/presets/*.json` (see W6) with thumbnails rendered
by the real engine. "Save as template" stores several selected text/sticker clips with relative times and
positions. Templates expose text fields for quick replacement in the inspector.

**T7 Captions workflow.** Batch style for the track or selection; add at playhead (`Ctrl+Shift+T`, unbound
today) with Enter to continue to the next caption; merge with next, split at caret, shift all by offset, stretch to fit, fix overlaps,
minimum gap, max characters per line; reading speed indicator (> 21 characters/s turns amber); multi-row list
with virtual scrolling for 2000+ cues; click seeks; active row follows playback. Caption animation:
`CaptionClip.animation: ClipAnimations` and **word highlight** `highlight: Option<WordHighlight { color,
background, mode: Karaoke|Pop|Box }>`; word times come from LRC/VTT word timestamps when present, else from
word length. ASS/SSA import (text, times, bold/italic/colour, alignment) and burn-in by normal export.

**T8 Font handling.** Missing-font warning with substitution list per project; optional "copy fonts into project
archive" (W8); live hover preview in the font picker through `live`; variable font weight slider when the face
has `wght`. Bundled fonts already cover Arabic; verify joined forms, lam-alef, tashkeel and mixed digits by
golden test.

**T9 Bubbles.** Make the 12 existing ids real, in the composite shader as signed-distance shapes fitted around
the content box: rounded, pill, speech, speechLeft, thought, burst, banner, tag, hexagon, circle, underline,
brackets. New `bubble_style: { fill: Color, stroke: Color, stroke_width: f32, padding: f32 }` with sensible
defaults. Thumbnails from the engine. Old projects that stored a bubble will now show it; mention it in the
changelog.

**S1 Smooth placement**, pointer drag from panel, guides, multi-select transform. Section 5.5.

**S2 Align, distribute, order.** Align to canvas or selection (6 ways), distribute horizontal/vertical, match
size; bring forward/back/front/back within overlapping layers (track reorder of the clip, not of the lane).

**S3 Custom sticker library.** Delete, rename, folders, recent and favourites (favourites also for built-ins,
effects, transitions, filters, text styles, SFX), search in all tabs. "Add image as sticker" from the bin.

**S4 Sticker controls.** Flip, opacity, blend, crop, tint (`tint: Option<{color, amount}>`), shadow/outline by
reusing the text distance-field pass on the sticker's alpha, effects stack
(`StickerClip.effects: Vec<EffectInstance>`, default empty).

**S5 Shapes and generators.** New `ClipKind::Shape(ShapeClip)` on sticker-kind tracks
(`Track::accepts`, `natural_track_kind`): rectangle, rounded rectangle, ellipse, triangle, polygon(n), star(n),
line, arrow, and full-canvas solid or gradient. Fields: `size: Vec2` (reference px), `fill: Option<Fill>`,
`stroke`, `corner`, `points`, `visual`, `animation`, `effects`, `mask`. Drawn by one WGSL SDF shader. UI: new
"Shapes" section in the Stickers tab, drag on canvas to draw. Solid/gradient background clips go to the video
track kind through `ClipKind::Shape` accepted there as well (magnet safe, default 5 s).
Migration: none (new variant after schema 2). Tests: golden per shape, placement vectors.

**S6 Crop on canvas.** Crop mode in the player for media, images and stickers: drag edges, pan the picture inside,
ratio presets, straighten ±45°, reset; Enter applies, Esc cancels. Replaces the modal crop dialog as default.

**S7 Masks.** Correct overlay (D-P09); new shapes `Text` (uses a text clip's glyphs), `Pen`:
`MaskShape::Path` with a static (not keyframed) `path: Vec<PathPoint>` (`point`, `tangent_in`, `tangent_out`) plus
animatable position, scale and rotation; closed path flattened to at most 128 segments and evaluated as SDF in the shader; add/remove/convert
points on canvas. Several masks per clip: `masks: Vec<MaskItem { mask, mode: Add|Subtract|Intersect }>`; the
old `mask` field stays and is read as the first item. Expansion parameter.

**S8 Track mattes.** `VisualProps.matte: Option<{ mode: Alpha|AlphaInverted|Luma|LumaInverted }>`: use the visible
layer directly above as the matte; that layer is then not drawn itself. Badge on both clips. Render: matte layer
to a texture, multiply. Edge: no layer above → draw normally. Golden for each mode.

**S9 Motion path editing.** Drag keyframe points on canvas; spatial Bézier tangents
`Keyframe.spatial: Option<{ tangent_in: Vec2, tangent_out: Vec2 }>` for position; add point by double-click on the path;
"Orient to path". Evaluate by arc length so speed follows the easing curve.

**S10 Corner pin / perspective.** `VisualProps.corner_pin: Option<[Animatable<Vec2>; 4]>`, homography in
`xform`. Four handles when active. Rendering order: after effects and mask, before opacity/blend.

**S11 Background per clip.** Canvas fill (blur, colour, image) already exists for the project; add a clip-level
override `visual.canvas_fill: Option<CanvasFill>` for main-track clips and "apply to all".

### 6.2 Timeline and editing

**L1 Tools.** Ripple, roll (command exists), slip (exists, needs feedback), slide (`SlideClip { id, delta }`:
moves the clip, neighbours absorb), razor all tracks with Shift, hand. See 5.6.

**L2 Linked editing and J/L cuts**, sync badge, resync. See 5.6.

**L3 Place modes and gap tools.** Insert, overwrite, replace, "fit to fill" (changes speed); close gap, close
all gaps on track, insert time (`InsertTime { at, duration }`), lift and extract for the in/out range
(`DeleteRange { range, ripple }`).

**L4 Track management.** Drag header to reorder within valid order (audio below main), height S/M/L or drag,
rename inline, colour, lock/hide/mute/**solo**, select all on track, delete empty tracks, per-track target for
paste and voice-over. Model: `Track { height: Option<u16>, color: Option<String>, solo: bool, volume_db: f32,
pan: f32 }`.

**L5 Markers.** Drag, double-click to edit label, colour, duration (`Marker.duration`, `Marker.note`), delete,
clip markers (`Clip.markers`, move with the clip), list panel with search, export as chapters (E6).

**L6 Source monitor.** Mark in/out on bin media (persisted in `MediaAsset.marks: Option<TimeRange>`), J/K/L,
insert (`,`), overwrite (`.`), append (`Shift+E`), video only / audio only, three-point editing with timeline
in/out. Drag from the monitor inserts the marked part. Subclips: named ranges in the bin.

**L7 Compound clips.** Double-click opens the nested timeline in the same editor with a breadcrumb
("Main › Compound 1"); commands gain a scope: `Command::InCompound { path: Vec<ClipId>, cmd: Box<Command> }`,
executed on the nested `Timeline` through the same functions (refactor `exec_one` to work on
`(&mut Timeline, &Context)`). The preview may show the nested or the full result. Rename, detach copy,
add clip to compound. Effects, filter, colour, mask, speed and animations on compound clips: add
the same optional fields as `MediaClip` (constant speed only). Depth limit 4, checked at creation.

**L8 Keyframes on the timeline.** Expand a clip to show one lane per animated property; drag, multi-select, copy,
paste, delete, change easing, retime a group by dragging its end; diamonds on the clip are draggable; `Alt+,`/`Alt+.`
nudge one frame. Keyframe clipboard `{ path, keys }`, pastes at the playhead on compatible properties.

**L9 Clip labels and info.** 8 colour labels, rename (F2 on non-text clips), clip properties popover, filter by
label, "select same source", "reveal in bin", used/unused marks in the bin.

**L10 Freeze, duplicate, auto-fill helpers.** Freeze with chosen length and keeping sound option; duplicate N
times; "Fit clip to range"; set default image and transition durations in settings.

**L11 Beat-synced cutting.** Beats already exist: add "Cut selected clips to beats of the audio track" (every
1/2/4 beats) and beat snapping toggles. Not AI.

**L12 Minimap and navigation.** Overview strip with viewport box; zoom to selection (`Shift+F`); go to timecode
(`Ctrl+G` is group, so use `=`/click on the timecode); follow playhead: page, smooth or off.

**L13 Multiple timelines per project.** `Project.sequences: Vec<Sequence { id, name, timeline, settings_override }>`
with `timeline` staying the first one, for compatibility. Tabs above the timeline. A sequence can be nested in
another; cycles are refused. Do this last in its phase; skip rather than half-build.

### 6.3 Workflow and organisation

**W1 Undo history panel.** List with labels, click to jump, current position, 500 entries as today.
Backend `history() -> Vec<{label, at}>`, `history_jump(index)`.

**W2 Media bin.** Folders (`Project.bins: Vec<Bin>`, `MediaAsset.bin`), grid/list view, sort by name, date,
duration, type, size; filters used/unused/missing/audio/video/image; rename; colour label; multi-delete; hover
scrub on thumbnails; metadata panel; replace footage everywhere; reveal in file manager; import folder as bins;
image sequence import (numbered files as one clip at chosen fps via the `ffmpeg` image2 pattern).

**W3 Adjustment layer, multi-edit, copy effects only.** Exists partly: complete per-attribute paste dialog with
checkboxes and remembered choice (`Ctrl+Alt+V`), "Remove attributes…".

**W4 Command palette** (`Ctrl+K`): all commands with shortcut and enabled state; effects, filters, transitions and
stickers insertable from it.

**W5 Workspaces.** Save and restore panel layouts; detachable player window for a second monitor
(`tauri::WebviewWindow` running the presenter only, fed by the same frame slot).

**W6 Preset library.** Apply project presets (D-I07) and add a global library in the data folder: clip look,
effect stacks, text style, colour grade, export preset. Apply = `paste_attributes` with the kinds the preset
contains; hover shows it live; import/export as `.flpreset` (JSON). Editing, renaming, folders.

**W7 Project safety.** Trash (D-X13), backups browser with restore-as-copy, project notes, templates ("New from
template"), storage location per project, "Save a copy".

**W8 Collect and archive.** "Package project": copies media (optionally trimmed to used ranges plus handles by
stream copy where keyframes allow, else whole files), fonts, LUTs and stickers into a folder or `.zip` with
relative paths; opening a package restores it. Relative media paths (`rel_path` exists but is unused) are tried
before absolute ones. `copyMedia` project option implemented (D-S10).

**W9 Interchange.** Export timeline as FCPXML 1.10 and CMX3600 EDL (cuts, dissolves, speed, clip names), and
OpenTimelineIO JSON import/export for cuts, gaps, markers and transitions. Unsupported features are listed in a
report. Tests: round trip of OTIO; XML checked against stored fixtures.

**W10 First-run help and discoverability.** Empty states with one clear action, tooltips with shortcuts on every
icon, a short interactive tour that can be skipped, tutorial project built from bundled assets.

### 6.4 Audio

**A1 Crossfades.** With a video transition, embedded and linked audio crossfade (equal power) across the same
window. Audio-only clips: `transition_out` allowed on audio tracks with kind ids `audio.equalPower`, `audio.linear`,
`audio.exponential`. Handles use real source material; when missing, hold silence and show a warning triangle.
Default 5 ms de-click fade at every audio cut.

**A2 Mixer panel.** Track fader, pan, mute, solo, peak/RMS meters per track, master fader and LUFS (momentary,
short-term, integrated) with target −14/−16/−23. Track volume with automation later drawn on the header lane:
`Track.volume_db: Animatable<f32>`; metering from the audio thread at 30 Hz.

**A3 Clip and track effects.** Chain `audio_fx: Vec<AudioFx>` on clips and tracks: 4-band parametric EQ plus
high/low pass, compressor, limiter, noise gate, de-esser, reverb, delay, pitch shift ±12 semitones, bass/treble
presets. Pure DSP in `cl-audio/src/fx/`, each with unit tests on sine/noise and no allocation while processing.
State must be continuous across chunk borders: process with lead-in as `render_chunk` does or key state by clip.

**A4 Ducking.** `Track.duck: Option<{ source: TrackId, amount_db, threshold_db, attack_ms, release_ms }>`: side-chain
in the mixer; "Convert to keyframes" button. Not AI.

**A5 Volume keyframes on the clip** with Ctrl+click, drag, and a rubber-band curve; fade handles with shape
choice (`fade_in_curve`, `fade_out_curve`: linear, equal power, exponential, S).

**A6 Channels.** Left only, right only, mono, swap, per clip; choose audio stream when a file has several
(`MediaClip.audio_stream: u32`, probed list in `ProbeInfo.audio_streams`).

**A7 Voice-over.** Input meter before recording, count-in option, monitoring off by default, punch-in at playhead,
takes on separate lanes, latency offset setting in ms with measured suggestion.

**A8 Waveform quality.** Peak + RMS drawing, dB scale option, stereo view on tall tracks.

### 6.5 Export

**E1 Export queue in the background.** Each job owns a snapshot `Arc<Project>`, its own `Renderer` instance and
media pool (limited cache), and runs in a worker thread; one job at a time. Editing and preview go on. Persist
pending jobs in `<data>/exports.json`. Panel: progress, fps, ETA, pause, cancel, reorder, retry, open file/folder,
log on failure. On low memory (< 1.5 GB available) do not start a second renderer: warn and offer blocking export.
Measured peak today is 1.6 GB for the whole CLI process, so budget caches at 384 MB per job.

**E2 Presets.** YouTube 1080p/4K, TikTok/Reels/Shorts 1080×1920, Instagram 4:5 and 1:1, X, WhatsApp (size-limited),
archive ProRes, web VP9/AV1, custom saved ones. All local encoder settings, no upload.

**E3 Settings completeness.** Custom resolution and fit/crop when aspect differs; every fps including project fps;
CRF/CQ mode; target file size (two-pass for software encoders); keyframe interval; encoder choice and speed; 10-bit
HEVC/AV1; audio bitrate, sample rate, mono; audio-only (WAV 16/24, FLAC, MP3, AAC, Opus); video-only; alpha export
(ProRes 4444, VP9 alpha, PNG sequence, transparent background option); image sequence PNG/JPEG; GIF with palette,
loop and dither; WebP/APNG animation. The compatibility table (D-X06) drives what is enabled.

**E4 Hardware encoders** on Windows and Linux: NVENC, AMF, QSV, VAAPI, Media Foundation; automatic fallback to
software when a hardware encoder fails in the first 2 seconds, with a notice.

**E5 Speed and correctness.** Smart range; correct frame count for all rates; `-color_*` tags; faststart for MP4/MOV;
preallocated pipe buffers (reuse frames instead of allocating 3 MB each); verify output with `ffprobe` and show
duration, size and codec at the end.

**E6 Chapters, metadata, captions.** Chapters from markers, title/author/comment, soft subtitles (mov_text/WebVTT) or
sidecar SRT next to burned-in captions.

**E7 Still frame.** Choose size, PNG/JPEG/WebP and folder; copy frame to clipboard.

### 6.6 Colour, effects, transitions

**C1 Scopes.** Waveform (luma/RGB parade), vectorscope with skin line, histogram. Compute shader over the preview
texture at ≤ 480 px width and 15 Hz, only when the panel is visible.

**C2 Grading workflow.** Before/after split wipe in the player, copy/paste grade, versions A/B/C, reset per section,
curve points with eyedropper, hue-vs-hue/sat/luma curves, white balance picker, LUT intensity on clip filter (D-I08),
"match exposure/white balance to reference frame" by histogram statistics (not AI).

**C3 Effects.** Reorder, duplicate, enable, effect masks (limit an effect to the clip's mask), adjustment
layers accept effects and masks, hover preview on the selected clip through `live`, favourites. Colour params get
keyframes only if the manifest says so.

**C4 Transitions.** Hover preview, replace by drop, alignment (centre, start, end), direction/colour params from the
manifest in the inspector, "add default transition" `Ctrl+Shift+D`, apply to all selected cuts, transitions between
overlay clips on the same track.

**C5 Time effects.** Optical-flow interpolation is **not** planned as GPU code; offer `minterpolate` as a rendered
"smooth slow motion" cache file per clip range, made in a background job, with frame blending as preview until ready.

**C6 Animated camera.** Pan-and-zoom (Ken Burns) presets for images writing ordinary keyframes; "auto-zoom" amounts.

**C7 Render cache.** "Render selection": pre-render a heavy range to an intra-frame proxy keyed by the hash of the
evaluated range; the timeline bar shows green/yellow/none; invalidated by hash, never used for export.

### 6.7 Application

**G1 Settings that work** (D-S10), search in settings, reset per page, import/export of settings and keymap.

**G2 Interface languages.** English and Arabic with full RTL mirroring of panels, menus, dialogs and inspector.
Timeline, player, timecodes, graphs and number fields stay left-to-right. See Phase 10.

**G3 Accessibility.** Roles and labels, focus order, visible focus, `prefers-reduced-motion`, UI scale 80–150 %,
contrast ≥ 4.5:1 in both themes, timeline clips reachable by keyboard (Tab to track, arrows between clips) with an
ARIA live description.

**G4 Diagnostics.** Local log viewer, "Copy diagnostics" (versions, GPU, encoders; no file paths unless ticked), safe
mode start (software rendering, default settings) after two crashes in a row.

**G5 Windows parity.** File drop (D-S01), encoders (D-X08), long paths, `\\?\` handling, font folders, installer checks.

---

## 7. Phases

Rules: finish a phase's acceptance list before starting the next. Every phase leaves a working application.
Tasks inside a phase are in dependency order. Owner priorities 1–3 are complete after Phase 4, so stopping early
still delivers what matters most. Commit style and branches are up to the instructions you were started with.
After each phase update `docs/PROGRESS.md`, `docs/DOCUMENTATION.md` and the changelog text, stating measured numbers.

### Phase 0. Green baseline and urgent safety fixes

| Task | What | Files |
|---|---|---|
| P0.1 | Reinstall node modules (D-B01). Confirm 82 UI tests and all checks of 2.2 | – |
| P0.2 | Icons by name (D-B02), version define (D-B03) | `Icon.tsx`, `vite.config.ts`, `mock.ts` |
| P0.3 | Export safety: temp file + rename, overwrite prompt, sanitised names, real folder, `~` expansion, source guard (D-X01, X02, X03) | `cl-export/src/pipeline.rs`, `settings.rs`, `app.rs`, `ExportDialog.tsx` |
| P0.4 | `preview_frame` for dialog thumbnails (D-X04) | `app.rs`, `commands.rs`, `protocol.rs`, both dialogs, mock |
| P0.5 | Paused presenter rule (D-P07), `duplicate` (D-P08), shortcut contexts (D-L16), Windows drop (D-S01), rename keeps undo (D-M14), project trash (D-X13) | `presenter.ts`, `actions.ts`, `App.tsx`, `app.rs`, `store.rs` |
| P0.6 | **Latency harness**: `bench/app/latency.ts`, built only with `VITE_BENCH=1`, drives the real app through `run`, typing, gizmo, slider, scrub, timeline drag and reports JSON on stdout through a debug-only Tauri command `bench_report`; `scripts/bench-app.sh` prepares isolated directories (2.4), generates the small and the 1000-clip project, runs the app, enforces a 120 s timeout, kills it, compares with 3.3 | new |
| P0.7 | Extend `scripts/ui-harness.py` with real IME events (`compositionstart/update/end`, `beforeinput`), wheel, and Esc helpers; add the regressions `drag-esc.js`, `header-identity.js`, `focus-shortcuts.js`, first as expected failures | `scripts/` |

*Accept:* all checks green; cancelling an export over an existing file leaves the old file byte-identical (test);
opening the Export dialog creates no files; harness reproduces the baseline of 3.2 within 25 %.

### Phase 1. Live-edit core

| Task | What | Depends |
|---|---|---|
| P1.1 | `edit::apply_uncommitted`, `live.rs` with tests: absolute commands, stale seq, rebase, error keeps view | – |
| P1.2 | `Editor` on `Arc<Project>`; media facts outside undo (D-M12); edit flags outside undo, compaction rule (D-M13); snapshot with rev and labels (D-S02, S03) | – |
| P1.3 | Edit worker, async commands (D-S11), `live_*` commands, publish order, `preview_time`, live seq in packets | P1.1 |
| P1.4 | WASM exports + mock; run `scripts/build-wasm.sh`; contract test in `ui/tests/ipc-contract.test.ts` | P1.3 |
| P1.5 | `ui/src/core/live.ts`, `animCommand`, latency meter; `Slider`, `NumberField`, `rows.tsx` gestures on `beginLive` (D-I02, I03, I10) | P1.4 |
| P1.6 | Port existing gizmo, mask, volume, fade, keyframe and curve gestures from transactions to `beginLive` without redesign | P1.5 |
| P1.7 | Large-project cost: profile `run` (9 ms p50). Expected culprits: second project clone, whole-timeline media hash in `sync_project`, `Object.values(project.clips)` effects in the UI. Fix what the profile shows | P1.3 |
| P1.8 | Interactive resolution, packet without extra copy (D-P16), stats churn (D-P15) | P1.3 |

*Accept:* a 200-step drag makes exactly one undo entry and `rev` +1; Esc makes none; importing a file and finishing a
proxy during a drag survives undo; autosave works while the inspector textarea has focus; 1000-clip gizmo drag p95 ≤ 33 ms;
late `live_update` after commit has no effect (test with artificial delay).

### Phase 2. Text (owner priority 1)

| Task | What |
|---|---|
| P2.1 | Schema 2, migration, v1 fixture and backup (5.9); new `TextStyle`/clip fields; span normalisation; bindings |
| P2.2 | Split `text.rs`; `layout()` two-pass with wrap, alignment, case map, bidi clusters (D-T01, T02, T03, T05, T13); `text_layout` IPC + mock; pixel and property tests in Latin, Arabic, mixed, CJK, emoji |
| P2.3 | `textEditModel.ts` (pure, fully unit-tested: input, spans, caret movement, word and line selection, bidi, UTF-16↔scalar) |
| P2.4 | `TextEditor.tsx` on canvas, interaction table, IME, add-text-opens-editor, captions (D-T07 … T10) |
| P2.5 | Undo grouping while typing (5.2); inspector editor shares the model (D-T11) |
| P2.6 | Text inspector redesign, `ColorPicker`, presets keep font/size (D-T12, I05, I11), T2, T3 UI |
| P2.7 | Wrap handles, box editing, text clip name follows content unless renamed |
| P2.8 | GPU text effects (5.4), incl. animation; benches `flickline-cli bench text` (plain/styled, 72/160 px, static/typing/animated) (D-T06) |
| P2.9 | Bubbles (T9, D-T04), curve (T4), stacked (T5), word highlight and caption workflow (T7, D-S05), templates (T6, D-S13), fonts (T8) |

*Accept:* section 3.3 typing targets; e2e types 300 characters at 15 per second with no lost or reordered character and a
caret that never moves backwards; Arabic paragraph with English word edits correctly in the middle; composition with
Enter does not close the editor; manual check with ibus (Japanese or similar) and an Arabic keyboard layout, recorded in
`PROGRESS.md`; toggling alignment changes pixels; old fixture renders as before for single-line text.

### Phase 3. Stickers, overlays and the canvas (priority 2)

| Task | What |
|---|---|
| P3.1 | `base_sizes` backend, `scene.ts`, hit testing, hover, click-through, multi-select, marquee (D-P01, P02, P05, P06) |
| P3.2 | Gizmo rewrite `Gizmo.tsx` + pure `gizmoMath.ts`: all handles, modifiers, group transform, HUD, Esc, nudge bursts (D-P03, P04) |
| P3.3 | Smart guides `guides.ts` |
| P3.4 | `dnd.ts`, player and timeline drop zones, live insert under pointer; remove HTML5 DnD and its timers (D-P12, P13, L10, L11) |
| P3.5 | Canvas context menu, zoom at pointer and pan (D-P10); split `Player.tsx` (1363 lines) into `Stage`, `Gizmo`, `MaskOverlay`, `TextEditor`, `TransportBar` |
| P3.6 | Mask overlay mapping (D-P09), eyedropper on source (D-P14) |
| P3.7 | S2 align/order, S3 library, S4 sticker controls, S6 crop on canvas, S9 motion path (D-P11) |

*Accept:* unit tests for matrix, hit and resize maths including rotated, flipped, `rotate90`, non-uniform, and
portrait canvas; dragging a sticker from the panel shows the real sticker on canvas before release; box and picture
differ ≤ 1 px after release; keyframed position creates or updates exactly one keyframe per drag; 0 long tasks;
targets of 3.3.

### Phase 4. Timeline and editing logic (priorities 3 and 5)

| Task | What |
|---|---|
| P4.1 | Linked editing in all commands, `unlinked`, ripple scope, split animation, group clamp and lane offset (D-M01 … M07, M17); tests M1–M4 |
| P4.2 | Speed windows (D-M08), shared `sourceTimeAt` vectors |
| P4.3 | Compound fixes (D-M09 … M11), replace media, paste attributes, keyframe clamp, arrange-layers rule, notices, error texts (D-M15, M16, M18 … M22) |
| P4.4 | `PasteClips`, `PlaceMode`, `SlideClip`, `DeleteRange`, `InsertTime` (D-L19, L3) |
| P4.5 | Gesture engine, keyed headers, auto-scroll, modifiers, tools, live layout preview, edge-frame preview (D-L01 … L09, L17, L18) |
| P4.6 | Rendering: mapped filmstrips and waveforms, volume envelope, image tiles (D-L12 … L14, D-L15) |
| P4.7 | UI for commands that have none (D-L20): track management (L4), markers (L5), gap tools, labels (L9), helpers (L10), navigation (L12) |
| P4.8 | Keyframes on the timeline (L8) |
| P4.9 | Split `Timeline.tsx` (1407 lines) into view, gestures, headers, toolbar, menu |

*Accept:* 1000-case proptest of random command sequences keeps invariants, sync of linked pairs and `apply → undo == before`;
no in-range command returns `Invariant`; e2e per gesture: preview equals the committed result exactly, Esc restores;
1000-clip timeline paint p95 ≤ 4 ms, drag p95 ≤ 33 ms; the five original e2e scripts still pass.

### Phase 5. Inspector and controls

P5.1 primitives (5.8) incl. label scrubbing and expressions. P5.2 multi-edit (D-I01, I04). P5.3 panels by capability
(D-I06, I08, I09, I12), property menus. P5.4 preset library and hover preview (W6, D-I07, C3, C4 hover). P5.5 attribute
dialogs (W3). P5.6 remove remaining `beginTxn` uses and `rafThrottle`; lint rule forbidding them in `ui/src/features`.

*Accept:* editing 20 selected clips is one undo step and ≤ 33 ms per step; every row works with keyboard only; component
tests for every primitive; no control writes when its value has not changed.

### Phase 6. Export, media and project safety

P6.1 compatibility table and dialog redesign (D-X05, X06, E2, E3). P6.2 background queue (D-X07, E1). P6.3 encoders and
fallback (D-X08, E4), E5. P6.4 jobs: pool, cancel, import progress (D-X10, X11). P6.5 cover, cache, status, name clashes
(D-X09, X12, X14, X15). P6.6 settings that work (D-S04, S06 … S10, G1). P6.7 media bin (W2), backups and trash UI (W7), archive
(W8). P6.8 chapters, metadata, subtitles, still frame (E6, E7).

*Accept:* `ffprobe` verification for every enabled codec/container/audio combination (table-driven test, 1 s clips); edit
and scrub while an export runs, with preview p95 ≤ 50 ms and output identical to an idle export; importing 200 files never
exceeds 4 `ffprobe`; package a project, move it, open it, everything resolves.

### Phase 7. Audio

P7.1 crossfades and de-click (A1, D-A01), prefetch of compounds (D-A02), speed-aware analysis (D-A04). P7.2 track volume,
pan, solo, mixer panel and meters (A2, D-A03), eye tooltip (D-A05). P7.3 effect chains (A3). P7.4 ducking (A4). P7.5 volume curve and fades on clip,
channels, streams (A5, A6). P7.6 voice-over, waveform (A7, A8), beat cutting (L11).

*Accept:* offline mix equals realtime blocks bit for bit within 1e-4 for the same project; mixing 16 tracks with EQ and
compressor uses ≤ 25 % of one core at 48 kHz; no underruns in 60 s playback of the stress project; click test: no
discontinuity above −40 dB at any cut.

### Phase 8. Visual features

P8.1 shapes and generators (S5). P8.2 mask list, pen mask (S7). P8.3 mattes (S8). P8.4 corner pin (S10), per-clip canvas fill (S11).
P8.5 transitions (C4). P8.6 scopes, grading (C1, C2). P8.7 effects on stickers, compounds and adjustment layers (C3, L7 fields).
P8.8 pan-and-zoom, smooth slow motion, render cache (C5 … C7).

*Accept:* a golden image per new render feature; preview and export frames of the same time differ ≤ 1/255 mean at equal size;
1080p with 3 new-feature layers renders ≤ 8 ms p95.

### Phase 9. Professional workflow

P9.1 source monitor and three-point editing (L6). P9.2 open compound in place (L7). P9.3 history panel (W1). P9.4 command palette
(W4), workspaces and second-screen player (W5). P9.5 interchange (W9). P9.6 multiple sequences (L13), only if everything before is done.

*Accept:* e2e: mark in/out, insert, overwrite; edit inside a compound, go back, undo across levels; OTIO round trip.

### Phase 10. Language, accessibility, polish, release

P10.1 Move all UI strings to `locales/en.json`; ESLint rule against literal JSX text and `toast('…')`; model errors use codes.
P10.2 Arabic catalogue `ar.json`, plural rules by `Intl.PluralRules`, `dir="rtl"` on the shell, logical CSS properties
(`margin-inline-*`), LTR islands for timeline, player and numbers; language from the system by default. P10.3 accessibility (G3).
P10.4 empty states, tour, tooltips (W10). P10.5 diagnostics and safe mode (G4). P10.6 Windows parity (G5) with the CI Windows job
running unit and smoke tests. P10.7 docs, `docs/LICENSING.md`, README claims checked against the app, ADRs for live edits (0018),
text pipeline (0019), linked editing (0020), schema 2 (0021). P10.8 full verification, section 9.

---

## 8. Risks and how to handle them

| Risk | Handling |
|---|---|
| Transparent-textarea editing behaves differently in WebKitGTK and WebView2 (composition order, `beforeinput`) | Keep all logic in the pure `textEditModel`; the DOM layer only reports text and selection. Test in the harness (WebKitGTK) and with recorded event sequences for both engines. Ask for a manual Windows test before release |
| Fixing alignment and drawing bubbles changes the look of old projects | Only for multi-line text and clips that already stored a bubble; it is what the UI had promised. State it in the changelog |
| GPU text differs between adapters | Tolerance goldens, CPU fallback, `FLICKLINE_CPU_TEXT=1` switch |
| Linked editing changes habits | Clear Alt escape, sync badge, tests first (P4.1 before any UI) |
| Edit worker introduces ordering bugs | One FIFO, one owner thread; stress test with random interleaving of live, commit, undo, background updates; rev check already detects gaps |
| Two renderers during export exhaust 7.6 GB RAM / 4 GB VRAM | Cache budgets, memory check, blocking fallback (E1) |
| Large refactors of `Timeline.tsx`, `Player.tsx`, `panels.tsx` regress behaviour | Move code first without changes, then change it; keep the old e2e scripts green at every step |
| cosmic-text cannot do a required layout (justify, vertical) | Only features listed here are promised; stacked text is laid out by us from single-cluster runs |
| External FFmpeg lacks an encoder (Fedora's `ffmpeg-free`, user systems) | Probe result drives the UI; explain what is missing instead of failing |
| Scope is very large | The order of phases is the priority order. Finish a feature or leave it out; never leave dead controls |
| Memory during builds | `-j 4`, never cargo and vite/webkit runs together, `cargo clean -p` instead of a second target dir |

---

## 9. Final verification checklist

**Automatic**
- [ ] All commands of 2.2, with 0 failures, 0 warnings and no new skipped tests; `scripts/e2e/run.sh` all PASS.
- [ ] `cargo clippy -p cl-audio --features output --all-targets -- -D warnings`.
- [ ] Bindings and WASM are current: regenerate both, `git diff --exit-code` on them.
- [ ] `scripts/bench-app.sh` small and 1000 clips meet 3.3; results stored in `docs/bench/app.json`.
- [ ] `flickline-cli bench` model, render, scrub, playback and text are no worse than 3.2 by more than 10 %.
- [ ] v0 and v1 fixtures open, save, reopen; a v0.1.5 project with every clip kind renders as before (documented exceptions only).
- [ ] No `TODO`, `unimplemented!`, dead settings or controls without effect: click through every control list in P10.7.

**Manual, in the real app with isolated directories (2.4)**
- [ ] Text: add, type in English and Arabic, mixed line, emoji, IME, multi-line, style a word, wrap, rotate and edit while rotated,
      undo while editing, finish by Esc and by clicking outside.
- [ ] Stickers: drag 10 from the panel to different places, move, scale, rotate, multi-select, align, guides, Esc, keyframe a path.
- [ ] Timeline: trim, ripple, roll, slip, slide, J cut, move across tracks, marquee, auto-scroll, zoom at pointer, markers, track
      reorder, solo; with the 1000-clip project too.
- [ ] Player: play, J/K/L, loop range, full screen, second monitor.
- [ ] Kill the process during editing; reopen; at most the last autosave interval is lost.
- [ ] Unplug a media folder: missing media is shown, relink works, export refuses with a clear list.

**Export of a real project.** Build a 60 s project from generated media (`gen-media`): 3 videos of different size, fps and codec,
one portrait, one image, one music file; linked audio with a J cut; two transitions with crossfade; a speed curve clip that was split;
a compound; an adjustment layer; a masked and a matted clip; styled Arabic and Latin text with spans, curve and bubble; 5 captions;
3 keyframed stickers; ducking and EQ.
- [ ] Export H.264/MP4, HEVC/MP4, VP9/WebM, ProRes/MOV and WAV, in hardware and software where available.
- [ ] `ffprobe`: exact frame count, duration within one frame, bt709 tags, expected streams.
- [ ] Frames at 12 fixed times match `flickline-cli render-frame` with PSNR ≥ 35 dB (H.264 at recommended bitrate).
- [ ] A/V sync: with a flash-and-beep source, offset at start, middle and end is ≤ 1 frame, also after the J cut and trims.
- [ ] Integrated loudness and peak are within 0.5 LU / 0.5 dB of the preview mix; no clipping above −1 dBTP limiter setting.
- [ ] Watch each file once completely. Cancel one export over an existing file and confirm that file is unchanged.

**Packaging**
- [ ] `src-tauri` release build starts from a clean profile; AppImage/deb/rpm and Windows installer jobs pass in CI.
- [ ] Offline: with the network disabled everything except the update check works.
- [ ] Licences of new fonts, shaders and dependencies are recorded.
- [ ] No window, server or temporary directory of yours is left, and nothing was written to the owner's folders.

---

## 10. Decisions taken in this plan

The implementer should follow these; the owner may overrule them.

1. Enter makes a new line in canvas text; Esc, Ctrl+Enter or clicking outside finishes and keeps the text.
2. Linked audio and video stay in sync for every edit unless Alt is held.
3. Corner scaling is centred (as in CapCut); Shift anchors the opposite corner.
4. A plain click on a clip still moves the playhead by default; it can be turned off.
5. Schema goes to version 2, so v0.1.5 cannot open projects saved by the new version (it shows its "too new" message). The
   original file is kept as `project.v1.json`.
6. The second interface language is Arabic, with full right-to-left layout.
7. Export runs in the background with its own renderer.
8. Clip drawing on the timeline stays Canvas2D and preview transport stays the custom URI scheme: both are measured to be fast enough.

### Not verified during the audit

- Nothing was run on Windows; all Windows defects are from reading the code.
- D-L16 (shortcuts dead after focusing the inspector) is traced, not executed.
- IME behaviour was tested with synthetic composition events, not with a real input method.
- `bench decode`, the release packaging and `scripts/build-wasm.sh`'s bindgen step were not run.
- Rows marked S need confirmation before fixing.
