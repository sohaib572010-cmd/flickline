# Flickline — implementation progress

Documentation: [`docs/DOCUMENTATION.md`](DOCUMENTATION.md); architectural decisions in [`docs/adr/`](adr/) (0001–0022).
This file records implementation status, verified checks/measurements, and remaining host-blocked items.

Last updated: 2026-12-31 (v1.1.0: new update system, [ADR-0022](adr/0022-updates.md)). Before that: 2026-12-30 (overhaul, see below). Before that: 2026-12-01 (Session 5: UI overhaul, light theme, stabilization, multicam, smart edits, Windows build & release prep).

## Overhaul (plan: [`docs/plans/OVERHAUL_PLAN.md`](plans/OVERHAUL_PLAN.md))

Released as v1.0.0.

| Phase | State |
|---|---|
| 0 Baseline and safety | **done** |
| 1 Live-edit core | **done** |
| 2 Text | **done** |
| 3 Stickers, overlays, canvas | **done** |
| 4 Timeline and editing logic | **done** |
| 5 Inspector and controls | **done** |
| 6 Export, media, project safety | **done** |
| 7 Audio | **done** |
| 8 Visual features | done: P8.1–P8.10. Preview and export are the same picture (mean difference 0.0000 of 255, `preview_and_export_look_the_same`); 1080p with pinned corners, mask + curves and matte on three video layers: 4.6 ms p95 with a new picture per layer and frame (`flickline-cli bench render --looks --unique`, target 8) |
| 9 Professional workflow | done: P9.1 source monitor, P9.2 compounds in place, P9.3 history panel, P9.4 palette, workspaces, second window, P9.5 OTIO/FCPXML/EDL. P9.6 (several sequences) left out: the plan makes it optional, and compounds that open in place cover nesting |
| 10 Language, accessibility, polish | done: P10.1–P10.8. The Arabic wording has not been read by a native speaker; the Windows build is type-checked from Linux and has a CI job, but was not run on Windows |

### Input → picture latency (`scripts/bench-app.sh`, real app, 60 Hz headless Wayland, p50 / p95 / max ms)

| Metric | small: before | small: final | 1001 clips: before | 1001 clips: final | target p95 (1000 clips) |
|---|---|---|---|---|---|
| typing | 20 / 22 / 43 | 6 / 10 / 13 | 27 / 30 / 52 | 12 / 16 / 18 | 33 |
| typing, styled | 21 / 38 / 39 | 10 / 13 / 16 | 49 / 52 / 56 | 18 / 22 / 23 | 40 |
| gizmo drag | 20 / 28 / 30 | 6 / 8 / 9 | 26 / 35 / 50 | 14 / 17 / 18 | 33 |
| slider drag | 45 / 69 / 82 | 11 / 15 / 18 | 57 / 83 / 97 | 20 / 23 / 25 | 33 |
| scrub | 19 / 25 / 187 | 5 / 12 / 183 | 20 / 25 / 27 | 10 / 13 / 16 | 33 |
| one command | 21 / 25 / 27 | 3 / 6 / 8 | 34 / 38 / 40 | 6 / 15 / 23 | – |
| timeline paint | 1 / 2 / 2 | 0 / 1 / 1 | 4 / 6 / 12 | 1 / 2 / 4 | 4 |
| frames > 66 ms | 12 | 0 | 46 | 0 | 0 |

The scrub maximum is the first decode of a new GOP.

### Notes and deviations

* **P1.8, the largest win was not in the plan.** The shell set `WEBKIT_DISABLE_DMABUF_RENDERER=1` whenever an NVIDIA
  driver and Wayland were present. That fallback blocks the page for one to three refreshes on every canvas repaint. It
  is now used only when a display is connected to the NVIDIA card (hybrid laptops usually drive the panel from the
  integrated GPU). *Settings → Compatibility rendering* and the environment variable still force it.
* P1.3: background facts (`UpdateMedia`) take the session lock and a publish-order lock instead of going through the
  edit thread.
* P1.7: validation no longer clones every clip; project duration and "is this media used" are computed once per
  revision. `sync_project` hashes the media list only (a few µs) and was left alone.
* P1.8: gesture steps slower than 25 ms on average are drawn at half size (never below 640 px) until the hand rests
  120 ms. The switch lives in the playback worker, not in a UI message. D-P16: copying a packet costs < 0.1 ms at the
  preview size, so the ring still hands out copies (a reload or second reader needs the last frame).
* `scripts/bench-app.sh` type-checks first and reports the stage it is stuck in.
* Order: the Rust editing model of Phase 4 came before the rest of Phase 3; the model, renderer and audio engine for
  Phases 3, 7, 8 and 9 were extended in one go, their UI follows in phase order.
* P2.8: the CPU text pipeline stayed (cached layout + glyph effects) because it meets the targets; no GPU text path.
  The caption parser is the Rust one, also in the browser build (WASM).
* P3: text masks are covered by track mattes. The crop frame turns, not the picture, while straightening. The
  eyedropper samples a clean render of the clip (5×5 mean).
* P4: roll and slip show one frame in the player instead of two. New tracks appear as an insertion line during a
  gesture. Shift+Alt while dragging overwrites, Alt alone duplicates. F2 renames, or edits text on text clips.
* P5: preset library in one `library.json` instead of `presets/*.json`. No separate angle dial: the rotation row's
  label scrubs, its slider and field do the rest.
* P6: `cl-app/exports.rs` runs one export at a time with its own renderer; the queue survives a restart. Editing during a
  720p export: frame after seek p50 2.4 ms, p95 8.3 ms, and the output is frame-identical to an export on an idle app.
  The format table (every container × codec × sound) is checked with ffprobe in `cl-export/tests/formats.rs`.
  Deviations: "storage location per project" is covered by packaging to a folder; with little memory the export shares
  the preview renderer and says so, instead of asking.
* P6: project setting `proxyMode` became `proxies` (`auto`, `always`, `never`).
* P7: voice-over opens the microphone when the card opens, records to disk while running, and places the take by the
  capture time of its first sample against the playback clock, so the device delay needs no measuring by hand; an extra
  offset stays available. 60 s of 80 clips on 4 tracks: 0 underruns, 0 dropped frames (`flickline-cli bench playback`).
* P7: waveforms hold peak and RMS of both sides; the cache file changed, old ones are cleared with the cache limit.
* P7: track volume is a plain fader, not keyframed. 5 ms de-click fades at cuts. Files with several sound tracks play
  the first one by default. Effects live in one file, `fx.rs`.
* P8: scopes are computed in the UI from the preview frame, not by a compute shader. The history list has no times.
* P8: rendered ranges are valid as long as a hash over the clips in the range stays the same, and are used for playing
  only; a still picture is always rendered. Smooth slow motion stores in-between pictures as a file with a higher frame
  rate in source time (up to 8 pictures per source frame). While such a file is still being made, pictures are blended.
* P9: copies of a compound are independent already (compounds are stored by value), so there is no "detach copy".
  OTIO keeps each clip's full data as metadata, so a file written by Flickline comes back complete; from other programs
  come cuts, gaps, speed, markers and dissolves. EDL has one picture track and two sound tracks. In FCPXML every
  transition becomes a dissolve. Whatever is left out is listed after saving or opening. Not checked in Resolve or
  Final Cut Pro (not available here).
  Beat cutting splits at beats.

* P10: the translation key is the English wording itself. Messages from the Rust core are matched by text
  (`ar-messages.json`), not by code. The app version is 1.0.0.
* P10.8, found by driving the release build with real mouse and keyboard input in a headless compositor, and fixed:
  exported files lacked the transfer and primaries colour tags; a logout or `kill` skipped the orderly shutdown and
  counted as a failed start; the second click of a double click on a project opened the import dialog; Ctrl shortcuts
  edited the project behind an open dialog; a project with a lost or damaged `meta.json` was missing from the list;
  *Export* left the playback running; two Arabic badges covered each other.

### Final verification (2026-12-30)

| Check | Result |
|---|---|
| `cargo fmt --check`, clippy (workspace, `src-tauri`, `cl-audio --features output`), bindings `--check` | pass |
| Windows target (`x86_64-pc-windows-msvc`) clippy, workspace and `src-tauri` | pass on 2026-12-30 before the last fixes of P10.8 |
| `cargo nextest run --workspace`, `PROPTEST_CASES=1000` | 336 passed; 3 skipped (marked as manual) |
| `src-tauri` tests | 8 passed, 1 ignored |
| `tsc`, `eslint`, `prettier`, `vitest` | pass (13 lint warnings, 0 errors), 211 tests |
| `scripts/e2e/run.sh` | 19 of 19 |
| `scripts/verify-export.py`: 60 s with every clip kind as H.264 and HEVC (NVENC and software), VP9, ProRes, WAV | pass: 1800 frames, right frame at 12 points, sound within 1 ms of the picture, −20.9 LUFS in every format, an export that is broken off keeps the old file |
| Release build in a headless compositor, clean profile | home, tutorial, tour, typing, moving a text, playback, export from the dialog (1800 frames), terminate, kill and recovery, safe mode, light theme, Arabic |

Not verified: a visible window on the desktop, real speakers and microphone, file drops from a file manager, an input
method (ibus), the second player window on a second screen, a real Windows system, the new CI jobs, FCPXML and EDL in
Final Cut Pro or Resolve.

## Environment status

| Item | State |
|---|---|
| Rust 1.100.1 (`rust-toolchain.toml`), `cargo-nextest`, `wasm-bindgen` 0.2.130 | installed (`source ~/.cargo/env`) |
| Node 22 + pnpm 10, TypeScript 6.0.3 | installed |
| `ffmpeg`/`ffprobe` 9.0.2 binaries | installed (used by the CLI media backend, ADR-0004) |
| WebKitGTK 4.1 runtime (`2.54.3`) + GObject introspection | installed (used by `scripts/bench-transport.py` and `scripts/bench-timeline.py`) |
| **Dev shim** (`scripts/dev-shim.sh`, ADR-0016) | generates stub `.pc` files + `.so` symlinks to the installed runtime libs so `src-tauri` and `cl-audio --features output` (cpal) build, test, and run without `-devel` packages |
| **System dev packages** (`ffmpeg-devel`, `clang-devel`, etc.) | **missing** (`sudo` required; see `README.md`). Only the optional `native` in-process FFmpeg feature stays blocked on C headers; the full desktop application builds and runs via the CLI FFmpeg backend + `dev-shim.sh`. |

Licensing: see [`docs/LICENSING.md`](LICENSING.md) and [`LICENSE`](../LICENSE) (**GPL-3.0-or-later**).

## Verification status before the overhaul (2026-12-01)

| Check | Result | Notes |
|---|---|---|
| `cargo fmt --check` | **pass** | clean across all workspace crates |
| `cargo clippy --workspace --all-targets -- -D warnings` | **pass** | clean across all 13 workspace crates |
| `cargo clippy -p cl-audio --features output --all-targets -- -D warnings` | **pass** | verified via `scripts/dev-shim.sh` |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | **pass** | verified via `scripts/dev-shim.sh` |
| `cargo run -q -p cl-bindings -- --check` | **pass** | generated TS types in `ui/src/core/ipc/bindings.ts` up to date |
| `cargo nextest run --workspace` (`PROPTEST_CASES=1000`) | **pass** | property tests, placement + easing vectors, 8 GPU golden tests (bundled Inter & Noto Color Emoji COLRv1), shader compile/render test, stabilization/multicam/smart-edit/denoise tests |
| `cargo test -p cl-audio --features output` | **pass** | includes WAV writer, cpal output, multicam onset sync & STFT denoiser tests |
| `cargo test --manifest-path src-tauri/Cargo.toml` | **pass** | verified via `scripts/dev-shim.sh` |
| UI `tsc --noEmit` | **pass** | strict TypeScript |
| UI `eslint src tests` | **pass** | 0 errors, 0 warnings |
| UI `prettier --check src tests` | **pass** | formatted |
| UI `vitest run` | **66 passed (10 test files)** | unit tests across model/store/timeline/inspector/keymap/mock |
| Production UI build (`pnpm --filter flickline-ui build`) | **pass** | `ui/dist/` ready for Tauri shell |
| Linux & Windows Release workflow (`.github/workflows/release.yml`) | **pass** | Ubuntu 22.04 AppImage/`.deb`/`.rpm`/`.tar.gz` + Windows x64 NSIS installer & portable `.zip` with bundled shared FFmpeg |

## Phase status (PLAN §23)

| Phase | Status | Notes |
|---|---|---|
| 0 Foundation & de-risking | **done** *(native FFmpeg spike blocked on `ffmpeg-devel`)* | Toolchain, 13-crate workspace + isolated `src-tauri/` (ADR-0014), Vite+Solid+TS UI, lint/format/CI, ADRs `0001`–`0017`, Tauri 2 shell (`cl-frame://`, `cl-media://`, 56 IPC commands), WebKitGTK transport & GPU render benchmarks recorded. |
| 1 Model, commands, persistence | **done** | `cl-core`, `cl-model` (all P0/P1 commands, diff-based undo ADR-0013, transactions, invariants, property tests, shared easing & placement vectors), `cl-project-io` (atomic save, autosave, rotating backups, crash recovery, migrations, relink, SRT/VTT/LRC), `cl-bindings`, `cl-wasm`, `cl-app`, UI mirror store. |
| 2 Media pipeline | **done** *(CLI backend; `native` blocked on `ffmpeg-devel`)* | Probe/import, frame-accurate seek, LRU decoder pool with 4-frame read-ahead, CPU cache, image/animated-image decode, posters, filmstrips, waveform peaks, indexed MJPEG proxies (`.cljpg`) with `cancel_job` & `job_progress`, `PcmPool`, audio extraction (`extract_audio`), disk-cached by content hash. |
| 3 Renderer & player | **done** | wgpu 30 compositor (`Rgba16Float`, 17 blend modes, 6 SDF masks, chroma key, 3D LUT + custom `.cube`, Basic/HSL/Curves/Wheels color grading, text, transitions, 51 effects, canvas background, HDR knee tone-map), 8 golden tests, I420 compute + async readback, `cl-frame://` binary stream, WebGL2 `I420Presenter` + `FrameRing`, player gizmo, safe zones, grid, Ratio menu, quality toggle, fullscreen, `CropDialog`, Ctrl+wheel zoom / Space+drag pan, inline double-click text editing, draggable mask handles, chroma-key eyedropper, spatial motion paths, Source Preview mode, performance overlay polling backend `playback_stats`. |
| 4 Playback & audio | **done** | Playback thread (seek coalescing, render-ahead, late-frame drops, loop range, J/K/L shuttle), `cl-audio` mixer + DSP (gain/keyframes, equal-power fades, pan, WSOLA time-stretch, 10 voice presets, EBU R128 loudness, spectral-flux beat detection, limiter), pitch-preserved shuttle up to 2× (muted > 2×), lock-free `rtrb` ring, real `cpal 0.18.2` output + runtime `set_audio_device` switching + `cpal` input voiceover recorder, 30 Hz `audio_meters` events, 40 ms scrub grains, `cl-app` 15 ms ticker. |
| 5 Editor UI & timeline | **done** | Full shell (custom top bar, menus, autosave status, inline rename, 5 layouts, splitters), Home screen with drag-drop project creation, all 9 left-panel tabs, Canvas2D 3-layer virtualized timeline with glyph/label sprite caching & vertical track culling (**2 ms p50 / 4 ms p95 on 1000 clips**), Cover picker dialog, Inspector with serialized command queue & transaction-wrapped gestures, keymap registry + Shortcuts dialog (all §18 shortcuts), shared Rust↔TS easing & placement vectors. |
| 6 Text, stickers, captions | **done** | Text engine (`cosmic-text`/swash, EDT stroke/glow, shadow, box, per-glyph animations), 44 style presets, 40 text animations, 12 templates, 12 bubbles, inline player text editing, 297 built-in stickers + custom sticker import (`import_sticker`), Captions track + list editor + find/replace + SRT/VTT/LRC import & native save-dialog export (`export_captions`), `scripts/fetch-fonts.sh`. |
| 7 Effects, transitions, filters, color, masks, keyframes | **done** | 51 WGSL effects, 42 WGSL transitions, 39 procedural 33³ LUT filters + custom `.cube` LUT import (`import_lut`), Adjustment Basic/HSL/Curves/Color wheels + adjustment layers, 6 SDF masks + player handles, chroma key + player eyedropper, 62 clip animations, keyframes + `KeyframePanel` (`Alt+K`) + player spatial motion paths, copy/paste attributes, Apply to all, Save as preset. |
| 8 Speed & advanced audio | **done** | Constant & curve speed + curve editor, reverse, freeze frame, frame blend, 10 voice changer presets, `measure_loudness` & `detect_beats` wired end-to-end with Inspector UI, voiceover recording (`start_recording`/`stop_recording` + `VoiceoverDialog` with 3 s count-in & live VU meter), `SeparateAudio` & standalone `extract_audio`. |
| 9 Export | **done** | Export dialog (480p–4K, bitrate presets + custom CBR/VBR, H.264/HEVC/AV1/ProRes/VP9, mp4/mov/webm, fps, audio formats, GIF export toggle, in/out & "Export selected clips" range, portal folder picker, Edit cover, live size estimate, progress/cancel, post-export Open folder / Play), HW encoder probe (`h264_nvenc` / VAAPI / SW fallback), async I420 readback + bounded 8-frame writer thread, still-frame PNG/JPEG, `ffprobe`-validated export test (**3.03× realtime** on 1080p30 H.264). |
| 10 Polish & packaging | **done** | Settings dialog (real audio output/input selectors, live cache size + Clear cache), Project settings, Shortcuts, About, Relink missing media dialog (`relink_media` + `find_relink_candidates`), `docs/LICENSING.md`, `README.md`, `.github/workflows/ci.yml`, `src-tauri/tauri.conf.json` (`deb`/`rpm`/`appimage`), `packaging/` (`.desktop`, AppStream metainfo, SVG icon, Flatpak manifest), NVIDIA+Wayland `WEBKIT_DISABLE_DMABUF_RENDERER=1` auto-detection. |

## Bundled content status (PLAN §20)

| Kind | Plan target | Current |
|---|---|---|
| Video effects (WGSL + JSON) | ≥ 40 | **51** (all compile & render in `cl-assets/tests/shaders.rs`) |
| Transitions (WGSL + JSON) | ≥ 30 | **42** (all compile & render) |
| Filter LUTs (procedural 33³ `.cube`) | ≥ 36 | **39** (+ user `.cube` import) |
| Clip animations | ≥ 55 (20 In / 20 Out / 15 Combo) | **62** |
| Text styles / anims / templates / bubbles | ≥ 40 / ≥ 20 / ≥ 10 / ≥ 12 | **44 / 40 / 12 / 12** |
| Stickers | ~300 | **297** (+ user image/GIF/SVG/WebP import) |
| Sound effects | ~20 | **36** studio WAVs (CC0 1.0, `assets/sfx/`) |
| Bundled SIL OFL fonts | `scripts/fetch-fonts.sh` | **14** bundled families in `assets/fonts/` (13 text families + Noto Color Emoji COLRv1) |

## Performance (PLAN §3)

| Metric | Budget | Measured | Status |
|---|---|---|---|
| Preview transport (1080p I420, 3.11 MB, WebKitGTK 2.54.3, `docs/bench/transport.json`) | ≥ 250 MB/s, p99 ≤ 8 ms | custom URI scheme 2 in flight: **440 MB/s (142 fps)**; WebGL2 upload p50 1 ms; ≤ 720p panel res p99 5–8 ms | **PASS** |
| Timeline scroll/zoom (1000 clips, 20 tracks, WebKitGTK 2.54.3, 1600×900, 600 frames, `docs/bench/timeline.json`) | ≤ 8 ms p95 | **p50 2 ms, p95 4 ms, mean 2.51 ms** (`bg` 0.41 ms, `content` 2.07 ms, `overlay` 0.01 ms) | **PASS** |
| GPU render + I420 readback (1080p, 3 video layers + text, RTX 2050 Vulkan, `docs/bench/engine.json`) | ≤ 4 ms GPU + ≤ 3 ms readback | **render 1.25 ms mean (p95 1.51 ms), readback 1.51 ms mean (p95 1.90 ms), total 2.76 ms** | **PASS** |
| Model open + edit apply (1000 clips, 20 tracks, `docs/bench/engine.json`) | ≤ 1 s open, ≤ 5 ms p95 apply | **open 110.2 ms**, **apply 2.44 ms mean (p95 2.97 ms)**, **eval 0.010 ms** | **PASS** |
| Playback 1080p30 H.264 (10 s real media, `docs/bench/engine.json`) | 0 dropped frames | **311/300 frames rendered, 0 dropped, avg 14.23 ms** | **PASS** |
| 4K60 10-bit HEVC hardware decode (heavy-source auto HW decode) | realtime | **2.6 ms / frame** (down from 10.1 ms software decode) | **PASS** |
| Scrub latency (1080p H.264 drag steps, `docs/bench/engine.json`) | ≤ 50 ms proxy / ≤ 120 ms long-GOP p95 | **p50 7.50 ms, p95 12.33 ms** *(far jumps via CLI spawn: p50 480 ms; mitigated by `.cljpg` proxies / `native` backend)* | **PASS (drag)** |
| Export 1080p30 H.264 (`h264_nvenc`, 15 s / 450 frames, `docs/bench/engine.json`) | ≥ 3× realtime | **4.95 s (90.9 fps, 3.03× realtime)** | **PASS** |
| Filmstrip + waveform derivation (60 s 1080p, `docs/bench/engine.json`) | 10-min < 10 s | **0.95 s filmstrip + 0.48 s waveform** (~9.5 s extrapolated 10-min parallel) | **PASS** |

## Session log

### Session 5 (2026-12-01) — UI overhaul, light mode, stabilization, multicam, smart edits & Windows support
* **UI redesign & Light mode:** Replaced the home screen with a single clean toolbar (search, sort, grid/list toggle, quick media import, New project with canvas presets) and quiet empty state. Added tokenized **Light**, **Dark**, and **Match system** themes across all CSS tokens and the virtualized Canvas2D timeline. Replaced placeholder effect/transition/filter cards with real `wgpu` compositor-rendered thumbnails (`crates/cl-app/src/fxthumb.rs`) sourced from the open project's footage (or a procedural sample scene) and cached on disk.
* **Video stabilization (`crates/cl-media/src/stab.rs`, `cl-render`, `StabilizePanel`):** One-time per-file motion analysis (block matching + robust similarity transform fit), Gaussian or tripod-lock smoothing with automatic edge cropping, applied live on the GPU during both preview and export.
* **Multi-camera editing (`crates/cl-model/src/multicam.rs`, `crates/cl-audio/src/sync.rs`):** Sync angles by audio onset FFT cross-correlation, timeline position, or first frame; live angle viewer grid (`Alt+Shift+V`); live angle switching with keys `1`–`9` (even during playback) with one continuous master audio track; covered by `scripts/e2e/multicam.js`.
* **Smart editing tools & audio noise reduction (`crates/cl-app/src/smart.rs`, `cl-audio`):** Added **Split at scene changes** (single undo transaction), **Remove silences** (ripple delete with padding in one undo step), and real-time STFT spectral-gating **Audio Noise Reduction** (10.8 dB noise reduction while preserving voice-band tone within 0.03 dB) in preview and export.
* **Hardware decode & cross-platform reliability:** Enabled hardware decoding for heavy sources (4K60 10-bit HEVC `10.1 ms → 2.6 ms`/frame). Bundled COLRv1 Noto Color Emoji with bundled-font precedence and explicit emoji font selection so color emoji stickers render identically on every OS. Fixed golden `text_layer_renders_with_stroke` test to use bundled Inter. Stripped `APPDIR` library paths when spawning system `ffmpeg`/`ffprobe` from the Linux AppImage so newer distros (e.g. Fedora) import/export cleanly.
* **Windows x64 support & packaging:** Added bundled `<exe dir>/ffmpeg/ffmpeg.exe` resolution, hidden subprocess console windows, Windows Known Folder storage paths, Win32 process liveness checks, WebView2 `http://<scheme>.localhost/` custom protocol URLs, NSIS installer config (`src-tauri/tauri.windows.conf.json`), Windows icon, and CI/Release jobs building both `Flickline-windows-x64-setup.exe` and `Flickline-windows-x64-portable.zip` with a shared GPL FFmpeg build from `BtbN/FFmpeg-Builds`.
* **Documentation & fresh screenshots:** Updated `README.md`, `docs/DOCUMENTATION.md`, `docs/LICENSING.md`, `docs/PROGRESS.md`, and `.github/workflows/release.yml` release notes, and captured fresh dark + light UI screenshots across the Home hub and Editor workspace with real GPU-rendered thumbnails and original footage.

### Session 4 (2026-11-30) — stability & UX overhaul, part 1
Bugs reported by the owner, root-caused and fixed (verified in real WebKitGTK via `scripts/e2e/`):
* **Every submenu item was dead** (timeline clip menu Edit/Paste attributes/Separate audio/Range, the whole top-bar Menu, player Preview quality): submenus render in their own portal and the parent's outside-click handler closed the tree on `mousedown` before the item's `click`. `Menu` now shares a tree id across levels; added keyboard navigation (arrows/Enter/Esc).
* **`window.prompt`/`confirm` are no-ops in Tauri's WebKitGTK**: Save preset (timeline + inspector), Rename track, Rename/Delete project silently did nothing. Replaced by an in-app `askText`/`askConfirm` (`components/Prompt.tsx`).
* **Delete key in the media bin deleted timeline clips** (the panel never took focus; no media context existed). Added a `media` shortcut context (Delete/Backspace remove, Ctrl+A, Enter adds to timeline) with confirmation when media is used on the timeline; `resolve()` now ranks contexts by specificity and skips disabled commands.
* **Pixelated scrubbing**: scrub frames were rendered at `Quality::Half`, which also switched the decode size bucket (ffmpeg restart on every scrub start/stop, cache misses). Scrub now renders at preview resolution; the media pool's scrub mode shows the nearest decoded frame (±15) instead of respawning a decoder, and the exact frame follows 120 ms after the drag settles.
* **Playback stutter**: (1) the UI clock re-anchored on every 250 ms `clock_sync` using IPC arrival time → frames repeated/skipped; small drift is now slewed, real jumps still snap. (2) Crossing into a new clip spawned ffmpeg on the render thread → dropped frames; a prefetch thread now primes decoders 600 ms ahead at the clip's first frame (never touching the decoder that is playing). `bench playback`: 4 → **0 dropped** (cut), 0 dropped on split clip + 3 cuts + PiP.
* **Ghost artifacts on the timeline**: the drag-and-drop preview box stayed painted when WebKitGTK skipped `dragleave`/`drop` (OS drops handled by Tauri, cancelled drags); gestures whose `pointerup` was lost stayed active. Drop preview now expires without `dragover`, clears on window `drop`/`dragend`/blur; lost pointer capture cancels gestures; stale selection/transition/keyframe/media references are pruned after every patch.
* **Inspector Scale row never worked** (treated the 2-D scale as a number: showed `NaN %`, edits rejected). New `ScaleRow` (uniform, or Scale X/Y when uniform scale is off). An automated audit edits all 50 numeric inspector fields and confirms each changes the project.

New features:
* **Motion blur** (`VisualProps.motionBlur`, shutter as a fraction of a frame, 0–720°): the evaluator samples the clip transform over the shutter (keyframes and in/out/combo animations), the renderer accumulates 9 samples additively in Rgba16Float. Inspector panel for video, text and stickers with presets. GPU test `motion_blur_smears_along_movement`.
* **Fonts**: `font_catalog` (families + script coverage via cmap: Arabic, Latin, Cyrillic, Greek, Hebrew, Devanagari, Thai, CJK, Japanese, Korean), `import_fonts` (.ttf/.otf/.ttc into `<data>/fonts`, loaded at startup), `reload_fonts` (fonts installed while running), `cl-media://localhost/font/<file>` for UI previews. New virtualized font picker: script filters, per-script samples, favorites, recent, imported, missing-font warning, Import/Refresh. Arabic shaping/bidi verified through cosmic-text (`Shaping::Advanced`); text inputs use `dir="auto"`.
* **UI regression suite**: `scripts/ui-harness.py` (offscreen WebKitGTK driver) + `scripts/e2e/run.sh` (editing, top menu, inspector values, fonts).

Known: `cl-render` golden `text_layer_renders_with_stroke` fails (PSNR 22 dB) with the original code too — the installed system font changed since the golden was recorded; regenerate with `UPDATE_GOLDENS=1` after review or bundle a test font.

### Session 3 (2026-11-30)
* **Timeline stress-test fixed (5.3× speedup)**: eliminated per-frame `ctx.font` FontConfig lookup stalls, added ruler glyph sprite atlas + LRU clip label sprite cache, vertical track culling, transition culling, and conditional clipping paths — WebKitGTK 2.54.3 1000-clip benchmark improved from 13 ms p50 / 19 ms p95 to **2 ms p50 / 4 ms p95**. Removed temporary `__prof` hooks and cleaned formatting.
* **Backend IPC & audio completion**: added `cl-audio::record` (`VoiceRecorder` with `cpal` input stream + 16-bit WAV writer + `input_devices`), `cl-engine` live `MeterLevels` + pitch-preserved shuttle up to 2× + runtime `AudioPlayer::switch_device`, `cl-media::audio::extract_audio_to_wav`, and wired 21 new IPC commands across `cl-app`, `src-tauri`, `tauri.ts`, and `mock.ts` (`measure_loudness`, `detect_beats`, `start_recording`, `stop_recording`, `list_input_devices`, `set_audio_device`, `relink_media`, `find_relink_candidates`, `extract_audio`, `import_lut`, `list_custom_luts`, `import_sticker`, `list_custom_stickers`, `export_captions`, `source_preview`, `cancel_job`, `cache_size_bytes`, `clear_cache`, `set_cover`, `open_path`, `reveal_in_folder`), plus 30 Hz `audio_meters` events.
* **Player & Inspector parity**: added `playback_stats` polling to debug overlay, Ctrl+wheel zoom & Space+drag pan, inline double-click `contenteditable` text editing, draggable mask handles, chroma-key eyedropper pixel sampling, spatial motion path overlay, and Source Preview mode in `Player.tsx`; wired loudness measurement, auto-beat detection, live stereo audio meters, eyedropper toggle, and custom `.cube` LUT import in `Inspector`.
* **Dialogs, Assets & Home UX**: added `RelinkDialog`, `CoverDialog`, and `VoiceoverDialog`; polished `ExportDialog` (portal folder picker, GIF export, Edit cover, Open folder / Play, Export selected clips), `SettingsDialog` (real output/input audio device dropdowns, cache size + Clear cache), `AssetPanel` (Source Preview, Relink, Proxy, Extract audio, Reveal in file manager, custom LUTs & stickers), `CaptionsTab` (native save dialog SRT/VTT/LRC export), `HomeScreen` (drag-drop project creation), and `scripts/fetch-fonts.sh`.
* **Benchmarks, vectors & docs**: added deterministic Rust↔TS placement vectors (`ui/tests/vectors/placement.json` + `ui/tests/placement.test.ts`), recorded all release CLI benchmarks in `docs/bench/engine.json`, added `docs/LICENSING.md`, and built the production UI bundle + release `src-tauri` desktop binary.
