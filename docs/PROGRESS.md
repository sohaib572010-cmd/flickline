# Flickline — implementation progress

Documentation: [`docs/DOCUMENTATION.md`](DOCUMENTATION.md); architectural decisions in [`docs/adr/`](adr/) (0001–0017).
This file records implementation status, verified checks/measurements, and remaining host-blocked items.

Last updated: 2026-12-01 (Session 5: UI overhaul, light theme, stabilization, multicam, smart edits, Windows build & release prep).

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

## Verification status (2026-12-01)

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
