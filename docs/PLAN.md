# Cutline: Technical Plan for a CapCut-class Video Editor for Linux

> **Working name:** `Cutline`. This is a placeholder and can be renamed. The product must **not** use the CapCut name, logo, icons or bundled CapCut assets. We reproduce the *workflow, layout and feature set*, not the brand.
>
> **Scope:** the core of CapCut Desktop (PC). No login, no cloud, no online asset store, no AI features.
> **Stack:** Rust (engine and backend) + TypeScript (UI) in a Tauri 2 shell. GPU rendering via wgpu. Media I/O via FFmpeg.
> **Reference material:** `docs/imgs/1.webp … 14.webp` (screenshots from CapCut's official "How to use" pages).

---

## 0. Table of contents

1. Product research summary (layout, features, shortcuts)
2. Scope: in, out, deferred
3. Non-functional requirements and performance budgets
4. Architecture overview and key decisions (ADRs)
5. Repository layout
6. Rust backend: crate-by-crate specification
7. Data model and time representation
8. Command, undo and persistence system
9. Rendering engine (GPU compositor)
10. Media pipeline (decode, cache, proxies, thumbnails, waveforms)
11. Audio engine
12. Playback engine and A/V sync
13. Preview transport (Rust → WebView)
14. Export pipeline
15. Frontend architecture
16. UI specification (panel by panel)
17. Feature specifications (detailed)
18. Keyboard shortcuts (default keymap)
19. IPC API surface
20. Built-in content (effects, transitions, filters, fonts, stickers)
21. Testing and quality strategy
22. Build, tooling, packaging
23. Implementation phases and acceptance gates
24. Risks and mitigations
25. Environment notes (developer machine)

---

## 1. Product research summary

### 1.1 Overall window layout (from screenshots)

```
┌──────────────────────────────────────────────────────────────────────────────────────┐
│ [logo] [Menu▾]  ✓ Auto saved: 10:42:02        <Project name>     [⊞▾] [Shortcuts] [Export] ─ □ ✕ │  Top bar (~36px)
├───────────────────────────────┬───────────────────────────┬──────────────────────────┤
│ Import Audio Text Stickers    │ Player                ≡   │ Video Audio Speed Anim.. │
│ Effects Transitions Captions  │                           │ Adjustment               │
│ Filters Adjustment       »    │   ┌───────────────────┐   │ ┌Basic┬Mask┬…─────────┐ │
│ ┌────────┬───────────────────┐│   │   preview canvas  │   │ │ Transform  ↺ ◇       │ │
│ │subnav  │ search            ││   │  (selection bbox, │   │ │ Scale ───●── 100% ◇  │ │
│ │• Device│ grid of assets    ││   │  rotate handle)   │   │ │ Position X  Y     ◇  │ │
│ │  Media │ (thumb, name,     ││   └───────────────────┘   │ │ Rotate 0.0°       ◇  │ │
│ │• Presets│ duration, +/↓)   ││ 00:00:09:04 00:00:26:02 ▶ │ │ [align buttons]      │ │
│ └────────┴───────────────────┘│     [Full][⊙][Ratio][⤢]   │ │ ☑ Blend  ☐ Stabilize │ │
├───────────────────────────────┴───────────────────────────┴──────────────────────────┤
│ [↖▾] ↶ ↷ | ⌶ ⌶[ ]⌶ 🗑 ⛉ ▯ ⟲ ◭ ⟳ ⌗        🎤 | magnet snap link axis | ⧉ ⊖ ──●── ⊕   │ Timeline toolbar
│        |00:00      |00:10      |00:20      |00:30 ...                                 │ Ruler
│ TI 🔒 👁            [CapCut]                                                  (text) │
│ ▣ 🔒 👁 🔊 … [Cover] [Daffodil… 00:00:26:02 ▮▮▮▮▮▮▮filmstrip▮▮▮▮]            (main) │
│ ♪ 🔒   🔊 …         [Silent Introduction ~~~~~waveform~~~~~~~~~~~~~~]         (audio) │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

* **Dark theme.** The window background is near-black (`#0f0f10`). Panels are rounded "cards" (`#1b1b1d`, radius ~8px) separated by a 4–6px gutter. Inputs and wells are `#232326` / `#2a2a2d`. Primary text is `#e8e8e8`, secondary `#8e8e93`. The accent is **cyan/teal** (`#00c3cc`–`#22d3d8`): active tab labels, the Export button, the playhead current-time text and toggles.
* **Clip colors on the timeline:** video/main is teal (`#1f6a70` body, light border when selected). Text is brick red (`#a6513e`). Effects are violet (`#6f55b5`). Audio is blue (`#1d4f8f` body, `#4aa3ff` waveform). Stickers are amber. Filters are green-teal. Adjustment is slate. Selected clips get a 1.5px white outline.
* **Top bar:** logo and app name, `Menu ▾` (File/Edit/… menus), auto-save status ("✓ Auto saved: HH:MM:SS"), centered project name (click to rename), layout switcher `⊞▾`, `Shortcuts`, `Export` (accent filled), and window controls (client-side decorations).
* **Left panel (asset browser):** a horizontal icon+label tab strip (`Import/Media, Audio, Text, Stickers, Effects, Transitions, Captions, Filters, Adjustment`) that scrolls with `»`/`«` when narrow. Below it, a **left sub-navigation** column of categories (collapsible groups marked with `▾`) and a **content area** with a search field, a filter button (`All ▾`, `Filter`) and a responsive grid or list of asset cards. Cards show a thumbnail, name, duration badge, a download/add icon and favourite ★. Hovering a video/effect card plays an animated preview. Clicking a card previews it in the Player. Dragging adds it to the timeline, and the `+` button adds it at the playhead.
* **Player (center):** header "Player" plus `≡` menu. The canvas has a letterboxed dark background. When a visual clip is selected it shows a **selection bbox** with 4 corner handles (scale) and a **rotate handle** (circular arrow below the box). The footer shows current timecode (accent), total duration, a frame-grid icon, play/pause, `Full` (preview quality), `⊙` (zoom/fit), `Ratio` (canvas aspect menu) and `⤢` (fullscreen).
* **Right panel (inspector):** context-sensitive tabs.
  * Nothing selected: **Details** shows Name, Path, Aspect ratio, Resolution, Color space, Frame rate, Imported media, Proxy, Arrange layers, plus a `Modify` button.
  * Video clip: **Video** (sub-tabs `Basic / Mask / …`), **Audio**, **Speed**, **Animation** (`In / Out / Combo`), **Adjustment** (`Basic / HSL / Curves / Color wheel`).
  * Text clip: **Text** (`Basic / Bubble / Effects`), **Animation**, **Tracking** (deferred).
  * Audio clip: **Basic**, **Voice changer**, **Speed**.
  * Effect clip: **Special effects** (Details: Name plus effect params like Speed).
  * Every animatable property row has `↺` (reset) and `◇` (keyframe toggle) with `‹ ›` (prev/next keyframe). Footer actions: `Save as preset`, `Apply to all`.
* **Timeline:**
  * Toolbar, left: tool selector (`Select ▾` / `Split`), Undo, Redo, Split, Delete left, Delete right, Delete, Add marker, Freeze frame, Reverse, Mirror, Rotate, Crop, and more depending on selection.
  * Toolbar, right: Record voiceover 🎤, **Main track magnet**, **Auto snapping**, **Linkage**, **Preview axis**, timeline-fit, zoom slider with `⊖ ⊕`.
  * Ruler with `|00:00 |00:10` style ticks adapting to zoom.
  * Track headers: type icon, lock, hide (eye), mute (speaker) and `…` menu. The main track also has a **Cover** button that sets the project thumbnail.
  * Main track sits in the middle. Overlay/text/effect tracks stack **above** it and audio tracks **below**. Empty state reads "Drag material here and start to create".
  * Clips show a name and duration label, a filmstrip thumbnail strip, a waveform lane on video clips with audio, keyframe diamonds, a speed badge and transition chips at cut points.
  * Playhead: a vertical white line with a draggable head on the ruler. When Preview axis is on, a hover "skimmer" line shows what the hover position looks like.
* **Clip context menu** (from screenshot 7): Copy (Ctrl+C), Cut (Ctrl+X), Copy attributes (Ctrl+Shift+C), Paste attributes, Delete, Split scenes, Edit ▸, Trim clip, Export selected clips, Create compound clip (Alt+G), Undo compound clip, Save preset, Group, Separate audio ▸, Ungroup, Deactivate clip (V), Link to media, Extract audio, Sync video and audio, Replace clip, Range ▸, Render ▸.
* **Export dialog** (screenshots 6, 14): cover preview with `Edit cover`, Name, Export to (path + folder picker).
  * Video ☑: Resolution (480p/720p/1080p/2K/4K), Bit rate (Lower / Recommended / Higher / **Custom** → kbps field + CBR/VBR), Codec (H.264 / HEVC / AV1), Format (mp4 / mov), Frame rate (24/25/30/50/60), Color space: Rec.709 SDR.
  * Audio ☑: Format (MP3 / WAV / AAC / FLAC).
  * Footer: "Duration: 27s | Size: about 26 MB", `Export`, `Cancel`.

### 1.2 Features in CapCut Desktop, and our classification

| Area | CapCut feature | Ours |
|---|---|---|
| Project | Home screen with draft list, create/open/rename/duplicate/delete, autosave, project settings (ratio, resolution, fps, proxy, arrange layers) | **In** |
| Media | Import files/folders, drag-and-drop, media bin, presets, subprojects (compound clips), relink missing media | **In** |
| Media | Stock material, Spaces (cloud), Brand assets | **Out** (online/cloud) |
| Timeline | Multi-track, main track magnet (ripple), snapping, linkage (attach overlays to main clip), preview axis (skimming), markers, split/split-all, delete left/right, ripple delete, trim, roll, slip, move between tracks, group, compound clip, deactivate clip, freeze frame, reverse, mirror/flip, rotate, crop, replace clip, copy/paste attributes, extract/separate audio, zoom/fit | **In** |
| Visual | Transform (scale/uniform/position/rotate/align), opacity, blend modes, canvas background (color/blur/image), mask (linear/mirror/circle/rectangle/heart/star; feather, invert, round corners), chroma key, crop with ratios | **In** |
| Visual | Stabilize (classic, non-AI), remove flicker | **Deferred (P2)** |
| Visual | Remove BG (auto), Retouch, Auto reframe, Relight, Enhance visual | **Out** (AI) |
| Color | Basic (temperature, tint, saturation, exposure, contrast, highlights, shadows, whites, blacks, brilliance, sharpen, vignette, fade, grain), HSL (8 ranges), Curves (RGB/R/G/B), Color wheels (lift/gamma/gain/offset), LUT (.cube) with intensity, adjustment layers, Apply to all, Save as preset | **In** |
| Color | Color match, AI color correction | **Out** (AI) |
| Effects | Video effects library (categories), body effects (AI segmentation) | Video effects **In** (our own WGSL library); body effects **Out** |
| Transitions | Transition library between clips with duration | **In** (our own library) |
| Filters | LUT-style filter library with intensity | **In** (our own procedurally generated LUTs, plus user .cube import) |
| Animation | In/Out/Combo clip animations, keyframes for all animatable properties, easing / graph editor | **In** |
| Speed | Normal speed (0.1×–100×, change pitch toggle), Curve speed (presets Montage, Hero, Bullet, Jump cut, Flash in, Flash out + custom), reverse, freeze frame | **In** |
| Speed | Smooth slow-mo (optical flow) | **Deferred**; P1 offers frame blending |
| Text | Add text, presets/styles, font, size, bold/italic/underline, case, color, stroke, background (box), shadow, glow, letter/line spacing, alignment, text animations (in/out/loop), bubbles, text templates | **In** (bundled local presets) |
| Text | AI packaging, AI generated, AI writer, Text to speech | **Out** |
| Captions | Add captions manually, caption track, batch style, import/export SRT/VTT/LRC, split caption | **In** |
| Captions | Auto captions, auto lyrics, bilingual, keyword highlight, filler words | **Out** (AI) |
| Stickers | Sticker library, animated stickers, import own images/GIF/APNG/WebP | **In** (bundled open-licensed set + import) |
| Audio | Import audio, extract audio from video, volume (dB) with keyframes, fade in/out, normalize loudness (EBU R128), voice changer (classic DSP effects), speed with pitch preservation, record voiceover, beat markers (manual + classic onset detection), mute/solo track | **In** |
| Audio | Music/SFX online library, enhance voice, noise reduction (AI), vocal isolation, audio translator, TTS | **Out** (we bundle a small set of procedurally generated SFX) |
| Templates | Online templates | **Out** |
| Export | Video/audio export with all settings above, GIF export, export still frame, export selected clips, hardware encoding, background export with progress | **In** |
| Share | Share to TikTok/YouTube | **Out** (needs login) |
| Other | Shortcut editor, settings (performance, cache, autosave, draft location), layout presets, multi-language UI scaffolding | **In** |
| Other | Motion tracking (classic KLT tracker) | **Deferred (P2)** |
| Other | Multi-camera clip, scene detection ("Split scenes", classic histogram method) | **Deferred (P2)** |

### 1.3 Shortcut research

Community cheat sheets disagree on some bindings (the official app lets users rebind keys). Our default keymap is defined in §18. Conflicts were resolved by preferring what the official screenshots show (e.g. *Copy attributes = Ctrl+Shift+C*, *Create compound clip = Alt+G*, *Deactivate clip = V*), then the majority of sources.

---

## 2. Scope

**In scope (P0/P1):** everything marked **In** above.
**Deferred (P2):** stabilization, motion tracking, optical-flow slow-mo, scene detection, multi-cam, Lottie stickers, plugin SDK.
**Out of scope:** accounts/login, cloud/Spaces, online stock/music/templates, sharing to social networks, any ML/AI feature, telemetry.

Priority legend used below: **P0** = MVP-critical, **P1** = needed for "CapCut-class" parity, **P2** = later.

---

## 3. Non-functional requirements and performance budgets

These are hard requirements. The implementation must measure them (see §21.5).

| Metric | Budget |
|---|---|
| UI frame time during timeline scroll/zoom/drag (1000 clips) | ≤ 8 ms script+render per frame (≥ 60 fps, 120 fps capable) |
| Long tasks on UI thread | none > 50 ms; IPC handlers never block the main thread |
| Scrub latency (playhead drag → new frame visible), proxy or intra media | ≤ 50 ms p95 |
| Scrub latency, long-GOP 1080p H.264 original | ≤ 120 ms p95 |
| Playback 1080p30, 3 video layers + text + 2 effects, Intel iGPU | 0 dropped frames over 60 s |
| Playback 4K30 single layer H.264/HEVC with HW decode | 0 dropped frames over 60 s |
| A/V sync error | ≤ ±15 ms |
| Audio | glitch-free at 48 kHz, ≤ 30 ms output latency |
| Cold start to interactive home screen | ≤ 1.5 s (release build) |
| Open 1-hour project with 500 clips | ≤ 1 s to interactive |
| Edit command round trip (apply + patch to UI) | ≤ 5 ms p95 |
| Export 1080p30 H.264 (HW encode available) | ≥ 3× realtime for simple timelines |
| Memory | Frame caches bounded by configurable budgets (default: 1 GiB GPU, 1.5 GiB CPU) |
| Crash safety | Never lose more than 2 s of edits; project files written atomically |

Quality standards:
* Rust: `#![deny(unsafe_op_in_unsafe_fn)]`, `clippy::pedantic` (selectively allowed), `-D warnings` in CI, no `unwrap()`/`expect()` in non-test code except on proven invariants (documented). Errors use `thiserror` in libraries and `anyhow` only at binary edges. Structured logging uses `tracing`.
* TypeScript: `strict: true`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`. No `any` (ESLint enforced). Types for IPC are generated from Rust (§19).
* Every public Rust module has unit tests. The model/command layer has property-based tests. The renderer has golden-image tests.

---

## 4. Architecture overview and key decisions

### 4.1 High-level diagram

```
┌──────────────────────────── Tauri 2 process ─────────────────────────────┐
│                                                                          │
│  WebView (WebKitGTK)                     Rust                            │
│  ┌──────────────────────────┐   IPC     ┌──────────────────────────────┐ │
│  │ SolidJS UI               │ ◄───────► │ app (tauri commands/events)  │ │
│  │  • panels, inspector     │  typed    │   │                          │ │
│  │  • timeline (Canvas2D)   │ (specta)  │   ▼                          │ │
│  │  • player presenter      │           │ ProjectActor (model, undo)   │ │
│  │    (WebGL2 YUV→RGB)      │           │   │ Arc<Snapshot> (arc-swap) │ │
│  │  • mirror store          │           │   ▼                          │ │
│  └───────────▲──────────────┘           │ PlaybackEngine ──► AudioEngine──► cpal (PipeWire)
│              │ frame packets            │   │   ▲ clock       (mixer, DSP)│
│              │ (binary transport §13)   │   ▼   │                       │ │
│              └──────────────────────────┤ Renderer (wgpu: Vulkan)       │ │
│                                         │   ▲ textures                  │ │
│                                         │ MediaPool (FFmpeg decode,     │ │
│                                         │  VAAPI/NVDEC/SW, caches)      │ │
│                                         │ JobSystem (thumbs, waveforms, │ │
│                                         │  proxies, export, indexing)   │ │
│                                         └──────────────────────────────┘ │
└──────────────────────────────────────────────────────────────────────────┘
```

### 4.2 Architecture decision records (ADRs)

Write each ADR as `docs/adr/NNNN-title.md` during implementation. The decisions:

1. **ADR-0001 Tauri 2 shell.** Rust plus a system WebView gives a small binary and native performance for the engine. Electron is rejected because it would duplicate the media stack in Node and bloat the app.
2. **ADR-0002 Rust owns all media work.** Decode, composite, effects, audio mixing and encode all happen in Rust. The WebView never decodes media (WebKitGTK's `<video>`/WebCodecs support is inconsistent and not frame-accurate).
3. **ADR-0003 GPU compositor on wgpu (Vulkan backend, GL fallback).** WGSL shaders. Internal working space is linear-light `Rgba16Float`, and output is Rec.709 SDR.
4. **ADR-0004 FFmpeg via `ffmpeg-next` 9.x** (system FFmpeg 9 on the dev machine). HW decode via VAAPI (Intel/AMD) and CUDA/NVDEC (NVIDIA), with automatic fallback to software. HW encode via VAAPI/NVENC, falling back to libx264/libx265/libsvtav1.
5. **ADR-0005 The project model is authoritative in Rust.** The UI holds a mirrored, read-only store updated by revisioned patches. All mutations go through `Command`s, which gives one source of truth for undo, autosave, render and export. Interactive drags are previewed optimistically in TS and committed as a single command on release.
6. **ADR-0006 Time is integer "flicks"** (1/705 600 000 s), stored in `i64`. Every common frame rate (23.976, 24, 25, 29.97, 30, 48, 50, 59.94, 60, 120) and sample rate (44.1k, 48k, 96k) divides evenly, so there is no float drift.
7. **ADR-0007 Preview transport.** Rust renders preview frames at *player-panel physical resolution*. A compute shader converts them to I420 and reads them back asynchronously through a triple-buffered staging ring. Frames stream as binary packets to the WebView, which uploads three `R8` textures to WebGL2 and converts YUV→RGB in a shader. Playback runs ahead into a bounded frame queue on the JS side, presented on `requestAnimationFrame` against the audio clock. The concrete transport (Tauri custom URI scheme vs. `tauri::ipc::Channel` raw vs. authenticated localhost WebSocket) is chosen by the **Phase 0 benchmark**. Target: ≥ 250 MB/s sustained and p99 ≤ 8 ms per 1080p I420 frame (3.1 MB). If no option meets this, use the fallback: a native GTK overlay (`gtk::Overlay` with a GL area beneath a transparent region of the WebView) driven by wgpu-hal GLES. The fallback is documented, not built, unless the benchmark fails.
8. **ADR-0008 Timeline UI on Canvas2D**, not DOM. It is virtualized to the visible range, uses layered canvases (static / clips / overlay) and is DPR-aware. DOM is used only for headers, menus and inline editors.
9. **ADR-0009 SolidJS** for the UI. Fine-grained reactivity without VDOM diffing suits a high-frequency mirror store.
10. **ADR-0010 Effects/transitions as data.** Each effect is a WGSL shader plus a JSON manifest describing parameters (type, range, default, animatable). The inspector UI is generated from the manifest.
11. **ADR-0011 Real-time audio safety.** The cpal callback does no allocation, locking or syscalls. It is fed by a lock-free SPSC ring (`rtrb`) from a mixer thread.
12. **ADR-0012 Type-safe IPC** via `specta` + `tauri-specta`, which generate TS bindings for commands, events and the model types. CI fails if the generated bindings are stale.

### 4.3 Threading model

| Thread / pool | Owns | Notes |
|---|---|---|
| GTK main thread (Tauri) | windows, webview | Never blocks. Tauri commands are `async` and dispatch to actors. |
| `project-actor` | `Project`, `UndoStack`, autosave scheduler | Single writer. Receives `Command`s over an mpsc channel and publishes `Arc<ProjectSnapshot>` via `arc_swap::ArcSwap`. |
| `render` | `wgpu::Device/Queue`, texture caches, pipelines | Serves render requests (preview / export / thumbnails-from-timeline). |
| `playback` | clock, scheduler, read-ahead planner | Drives render requests and the audio mixer. |
| decoder workers | one per active (media, stream) decoder | Bounded read-ahead queues. Seek-aware. Cancellable. |
| `audio-mixer` | mixing graph, DSP | Fills an `rtrb` ring ~100 ms ahead. |
| cpal callback | — | Copies from the ring only. |
| job pool (`rayon` + priority queue) | thumbnails, waveforms, proxies, keyframe index, LUT bake, export | Priorities: Interactive > Visible > Background. Cancellation tokens. Progress events. |

Communication uses `crossbeam-channel` / `tokio::sync` channels. Shared immutable data uses `Arc`. No global mutable state.

---

## 5. Repository layout

```
capcut-linux/
├─ Cargo.toml                 # workspace
├─ rust-toolchain.toml        # pinned stable
├─ package.json / pnpm-workspace.yaml
├─ crates/
│  ├─ cl-core/        # time (flicks), ids, rational, geometry, color math, errors (no I/O)
│  ├─ cl-model/       # project model, commands, undo, validation, migrations (no I/O)
│  ├─ cl-media/       # FFmpeg: probe, demux, decode (HW), seek index, frame/audio cache, proxies, thumbs, waveforms
│  ├─ cl-render/      # wgpu compositor, shaders, effects/transitions/filters runtime, text, masks
│  ├─ cl-audio/       # mixer, DSP (gain, fades, pan, pitch/time-stretch, voice FX, loudness), cpal output, recording
│  ├─ cl-engine/      # playback engine, scheduler, A/V sync, preview frame producer
│  ├─ cl-export/      # export pipeline: render→encode→mux; presets; GIF; still frames
│  ├─ cl-assets/      # built-in asset registry: manifests, fonts, stickers, LUT generation
│  ├─ cl-project-io/  # project storage, autosave, backups, recovery, relink, SRT/VTT/LRC
│  └─ cl-cli/         # headless CLI: probe, render-frame, export, bench (used in tests and CI)
├─ src-tauri/         # Tauri app: commands, events, URI schemes, state wiring, menus
├─ ui/                # Vite + SolidJS + TypeScript frontend
│  ├─ src/
│  │  ├─ app/            # shell, layout, panels, splitters, theming
│  │  ├─ core/           # ipc (generated bindings), store, commands/keymap, i18n, utils
│  │  ├─ features/
│  │  │  ├─ home/  media/  audio/  text/  stickers/  effects/  transitions/
│  │  │  ├─ captions/  filters/  adjustment/  player/  timeline/  inspector/
│  │  │  ├─ export/  shortcuts/  settings/
│  │  ├─ components/     # design-system primitives (Slider, NumberField, Toggle, Tabs, Menu, Dialog…)
│  │  └─ styles/         # tokens.css, base.css
│  └─ tests/
├─ assets/            # bundled content: effects/*.wgsl+json, transitions/, luts/, fonts/, stickers/, sfx/
├─ docs/  (PLAN.md, adr/, imgs/, ARCHITECTURE.md, PROGRESS.md)
└─ packaging/ (flatpak/, appimage/, desktop file, icons)
```

---

## 6. Rust backend: crate specifications

### 6.1 `cl-core`
* `Time(i64)` flicks with `const FLICKS_PER_SECOND: i64 = 705_600_000`. Conversions from/to `Rational` frame rates, sample counts, seconds (f64, display only) and timecode strings `HH:MM:SS:FF` (drop-frame aware for 29.97/59.94).
* `Rational { num: i64, den: i64 }` normalized.
* `FrameRate` presets. `snap_to_frame(t, fps)`.
* `TimeRange { start, duration }` with intersection/union helpers.
* Strongly typed IDs: `ProjectId, MediaId, TrackId, ClipId, KeyframeId, MarkerId, TransitionId` (UUIDv7 newtypes, serde as strings).
* Geometry: `Vec2`, `Rect`, `Affine2` (use `glam`).
* Color: sRGB↔linear, Rec.709/601/2020 matrices, `Color { r,g,b,a }` (linear f32), hex parsing.

### 6.2 `cl-model`
The data model of §7 plus commands of §8. Pure logic, deterministic, exhaustively tested.

### 6.3 `cl-media`
Probe, decode, caches, background derivation jobs (§10).

### 6.4 `cl-render`
Compositor (§9), text (§9.6), effects runtime.

### 6.5 `cl-audio`
Mixer and DSP (§11).

### 6.6 `cl-engine`
Playback (§12) and preview producer (§13).

### 6.7 `cl-export`
Export (§14).

### 6.8 `cl-assets`
Loads `assets/` manifests at startup (embedded via `include_dir!` for release, read from disk in dev). Generates filter LUTs procedurally at build or first run.

### 6.9 `cl-project-io`
* Project root: `~/Videos/Cutline/Projects/<project-id>/`, configurable in Settings.
  * `project.json` holds the model (versioned schema, `"schema": N`).
  * `meta.json` holds name, created, modified, duration, cover path (for the fast home-screen list).
  * `cover.webp`.
  * `backups/project.<timestamp>.json` keeps the last 10 rotating backups.
* Derived caches live in `~/.cache/cutline/` (`$XDG_CACHE_HOME`): `thumbs/`, `waveforms/`, `proxies/`, `index/`, keyed by media content hash. There is an LRU size limit with a "Clear cache" setting.
* Settings: `~/.config/cutline/settings.json`, `keymap.json`.
* Atomic write: write `*.tmp`, `fsync`, `rename`, `fsync` the directory.
* Autosave: debounce 1.5 s after the last committed command, plus a hard flush every 30 s. A `.lock` file holds the PID, and a stale lock on startup triggers crash recovery from the newest of project/backup.
* Schema migrations: `migrate(v_n) -> v_{n+1}` functions with fixture tests.
* Media relink: missing media are flagged. A relink dialog searches by filename and size in a chosen folder.
* Caption import/export: SRT, WebVTT, LRC.

### 6.10 `cl-cli`
```
cutline-cli probe <file>
cutline-cli render-frame <project.json> --time 00:00:05:00 --out frame.png [--width 1920]
cutline-cli export <project.json> --preset 1080p-h264 --out out.mp4
cutline-cli bench transport|decode|render|export
```
The test suite uses this, and it lets you verify the engine without a GUI.

---

## 7. Data model

Rust types are serialized with `serde`, and TS types are generated by `specta`. Abbreviated:

```rust
pub struct Project {
    pub schema: u32,
    pub id: ProjectId,
    pub name: String,
    pub settings: ProjectSettings,
    pub media: IndexMap<MediaId, MediaAsset>,
    pub timeline: Timeline,
    pub presets: Vec<Preset>,          // user "Save as preset" items
}

pub struct ProjectSettings {
    pub canvas: Canvas,                // width, height, aspect preset (Original|16:9|9:16|1:1|4:3|3:4|21:9|2.35:1|2:1|1.85:1|Custom)
    pub fps: Rational,                 // default 30/1; "Original" = first clip
    pub sample_rate: u32,              // 48000
    pub background: CanvasFill,        // Color | Blur{amount} | Image{media}
    pub color_space: ColorSpace,       // Rec709Sdr (only option in P0/P1)
    pub proxy_mode: bool,
    pub arrange_layers: bool,          // auto-pack overlay tracks (CapCut "Arrange layers")
    pub cover: Option<CoverSpec>,      // frame time or image
}

pub struct MediaAsset {
    pub id: MediaId,
    pub path: PathBuf,                 // absolute
    pub rel_path: Option<PathBuf>,     // relative to project dir if inside
    pub kind: MediaKind,               // Video | Audio | Image | AnimatedImage
    pub info: ProbeInfo,               // duration, streams, fps, size, rotation, color (matrix/primaries/transfer/range), has_audio, sample_rate, channels
    pub content_hash: String,          // xxh3 of size+mtime+first/last 1MiB
    pub status: MediaStatus,           // Ok | Missing | Unsupported
}

pub struct Timeline {
    pub tracks: Vec<Track>,            // index 0 = top-most visually; one has `is_main = true`
    pub markers: Vec<Marker>,          // {id, time, color, label}
    pub groups: Vec<ClipGroup>,        // clip groups (Ctrl+G)
}

pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,               // Video | Audio | Text | Sticker | Effect | Filter | Adjustment | Caption
    pub is_main: bool,
    pub name: Option<String>,
    pub locked: bool, pub hidden: bool, pub muted: bool,
    pub clips: Vec<Clip>,              // sorted by start, non-overlapping (invariant)
}

pub struct Clip {
    pub id: ClipId,
    pub start: Time,                   // timeline position
    pub duration: Time,                // timeline duration (after speed)
    pub enabled: bool,                 // "Deactivate clip" (V)
    pub kind: ClipKind,
    pub transition_out: Option<Transition>,  // transition to the next adjacent clip on same track
    pub link: Option<ClipLinkId>,      // A/V link group (separate audio)
    pub attached_to: Option<ClipId>,   // linkage: overlay attached to a main-track clip
}

pub enum ClipKind {
    Media(MediaClip),
    Text(TextClip),
    Sticker(StickerClip),
    Effect(EffectClip),                // effect applied to layers below in its time range
    Filter(FilterClip),                // LUT filter applied to layers below
    Adjustment(AdjustmentClip),        // color adjustment layer
    Compound(CompoundClip),            // nested Timeline + own settings
    Caption(CaptionClip),
}

pub struct MediaClip {
    pub media: MediaId,
    pub source_in: Time,               // in source time
    pub speed: Speed,                  // Constant{rate, preserve_pitch} | Curve{points: Vec<(f32 pos 0..1, f32 rate)>, preset}
    pub reversed: bool,
    pub freeze: Option<Time>,          // freeze-frame clips reference a single source time
    pub visual: VisualProps,           // for video/image
    pub audio: AudioProps,             // for media with audio
    pub effects: Vec<EffectInstance>,  // clip-scoped effects stack (applied in order)
    pub filter: Option<FilterInstance>,
    pub adjustment: ColorAdjust,
    pub mask: Option<Mask>,
    pub chroma_key: Option<ChromaKey>,
    pub animation: ClipAnimations,     // in/out/combo
}

pub struct VisualProps {
    pub position: Animatable<Vec2>,    // canvas-normalized, (0,0) = center; UI shows pixels
    pub scale: Animatable<Vec2>,       // uniform flag stored separately
    pub uniform_scale: bool,
    pub rotation: Animatable<f32>,     // degrees
    pub opacity: Animatable<f32>,      // 0..1
    pub blend_mode: BlendMode,         // Normal, Darken, Multiply, ColorBurn, Lighten, Screen, ColorDodge, Add, Overlay, SoftLight, HardLight, Difference, Exclusion, Hue, Saturation, Color, Luminosity
    pub crop: Crop,                    // normalized rect + ratio lock + rotation
    pub flip_h: bool, pub flip_v: bool,
    pub rotate90: u8,                  // 0..3
}

pub struct Animatable<T> { pub base: T, pub keyframes: Vec<Keyframe<T>> }   // keyframes sorted, times relative to clip start
pub struct Keyframe<T> { pub id: KeyframeId, pub t: Time, pub value: T, pub interp: Interp }
pub enum Interp { Hold, Linear, Bezier { out: Vec2, in_: Vec2 }, Preset(EasePreset) } // EasePreset: EaseIn, EaseOut, EaseInOut, …
```

Further types: `AudioProps { volume_db: Animatable<f32>, pan, fade_in, fade_out, normalize: Option<LufsTarget>, voice_fx: Option<VoiceFx>, beats: Vec<Time> }`. `TextClip` (§17.6). `Mask` (§17.4). `Transition { kind_id, duration, params }`. `EffectInstance { effect_id, params: Map<String, Animatable<ParamValue>>, enabled }`. `ClipAnimations { in_: Option<AnimRef>, out: Option<AnimRef>, combo: Option<AnimRef> }` where `AnimRef { preset_id, duration }`.

**Invariants** (checked by `Project::validate()` in debug builds and in property tests):
1. Clips on a track are sorted and non-overlapping.
2. The main track exists exactly once when any visual media exists. With main-track magnet on, the main track is gapless starting at 0.
3. `transition_out` duration ≤ min(available handles, clip durations / 2).
4. Keyframes are sorted with unique times per property.
5. References resolve (media, attached_to, links, groups).
6. Track kinds match clip kinds (Media clips go on Video/Audio tracks, Text on Text, …).

---

## 8. Commands, undo and patches

* `enum Command` covers every mutation. P0 set:
  * `ImportMedia{paths}`, `RemoveMedia{ids}`, `RelinkMedia`
  * `InsertClips{at, track: TrackTarget, items}` (TrackTarget = Existing(id) | NewAbove(id) | NewBelow(id) | Main)
  * `MoveClips{ids, delta_time, track_delta | target_track}`, `TrimClip{id, edge: Start|End, new_time, ripple: bool}`, `RollEdit`, `SlipClip`
  * `Split{time, scope: Selected|AllTracks}`, `DeleteClips{ids, ripple}`, `DeleteLeft{time}`, `DeleteRight{time}`
  * `SetClipProps{id, patch: ClipPatch}` (generic typed property-path patches)
  * `SetKeyframe{clip, prop_path, t, value, interp}`, `RemoveKeyframe`, `MoveKeyframe`
  * `AddTransition`, `SetTransition`, `RemoveTransition`
  * `Group/Ungroup`, `CreateCompound/ExplodeCompound`
  * `SeparateAudio`, `SetEnabled`, `Freeze{at}`, `Reverse`, `ReplaceClipMedia`
  * `CopyAttributes / PasteAttributes{ids, mask: AttrMask}`, `ApplyToAll{prop_group}`
  * `AddTrack/RemoveTrack/SetTrackFlags/ReorderTrack`, `AddMarker/MoveMarker/RemoveMarker`
  * `SetProjectSettings`
* `apply(&mut Project, Command) -> Result<Applied, EditError>`, where `Applied { inverse: Vec<Command>, changes: ChangeSet }`. Each command must be tested to satisfy `apply(inverse(apply(c))) == identity` (property test).
* **Transactions**: `BeginTransaction{label}` … `Commit`/`Rollback`. Slider drags and gizmo drags coalesce into one undo entry. Rollback restores state exactly.
* **Undo stack**: unbounded by count, memory bounded (≥ 500 entries). Undo/redo labels are shown in the Edit menu.
* **Patches to UI**: after each applied command, emit `ProjectPatch { rev, changes: Vec<EntityChange> }`, where `EntityChange` = Upsert/Remove of Track, Clip, Media, Marker, Settings. The UI store applies patches by revision. If it detects a gap it requests `get_project_snapshot`.
* **Editing semantics** (must match CapCut):
  * *Main track magnet ON*: the main track is gapless. Insert/move/delete ripples the main track, and attached overlays (Linkage ON) move with their main clip.
  * *Magnet OFF*: free placement, gaps allowed, no ripple.
  * *Auto snapping*: snap to playhead, clip edges, markers and beat markers within 8 px (UI-side). Hold `Ctrl` while dragging to bypass.
  * *Linkage ON*: overlays, text and stickers whose start lies within a main clip are attached to it, so moving or trimming that main clip moves them. Toggle with `` ` ``.
  * *Drop above main track* creates/uses an overlay track. *Drop on an occupied range* in an overlay track picks the next free track or creates one (CapCut behavior). *Arrange layers ON* auto-packs overlay tracks after edits.
  * *Delete left/right (Q/W)*: delete the portion of the selected clip (or of clips under the playhead on unlocked tracks if none selected) before/after the playhead, rippling when the magnet is on.
  * *Split (Ctrl+B)* splits selected clips at the playhead, or if none are selected, all clips under the playhead on the main track. *Ctrl+Shift+B* splits all tracks.
  * Locked tracks reject all edits. Hidden tracks don't render. Muted tracks don't mix.

---

## 9. Rendering engine (`cl-render`)

### 9.1 Device and resources
* `wgpu` 30.x, backend priority Vulkan, then GL. The adapter is selectable in Settings (Auto = prefer discrete if present and working; list all adapters). The device is created once. On device loss, rebuild and re-render the current frame.
* Texture pool keyed by `(w, h, format, usage)` that reuses allocations. A frame graph per render request allocates transient targets from the pool.
* Working format `Rgba16Float`, linear light, premultiplied alpha.

### 9.2 Frame evaluation
`render_frame(snapshot: &ProjectSnapshot, t: Time, target: RenderTarget, quality: Quality) -> RenderedFrame`

1. **Evaluate** the timeline at `t` into a flat `LayerList` (pure CPU and cacheable): for each track bottom-to-top (audio ignored; main track is the base), the active clip(s) (two during a transition), resolved source time (speed curve integration, reverse, freeze), evaluated animated properties (keyframes + In/Out/Combo animation offsets) and effects. Effect/Filter/Adjustment clips on upper tracks become **post-process layers** over the composite below them.
2. **Fetch** the source textures from the media pool (§10) for each `(media, source_time)` at the resolution needed (proxy when appropriate), as NV12/P010/YUV420P planes plus color metadata.
3. **Per-layer pipeline**:
   1. YUV→RGB, honoring matrix, range and transfer, then linearize. HDR (PQ/HLG) is tone-mapped to SDR (BT.2390 EETF).
   2. Crop, flip and rotate90.
   3. Chroma key (in YCbCr distance with smoothness, spill suppression).
   4. Clip color adjustments, then filter LUT (with intensity), then clip effects stack.
   5. Mask (SDF shapes with feather, invert).
   6. Transform (affine with bilinear/bicubic sampling; mipmaps when scaling down > 2×).
   7. Composite onto the accumulator with the blend mode and opacity.
4. **Transitions**: render clip A and clip B layers to separate targets, then run the transition shader with `progress ∈ [0,1]` (eased) into the track's layer.
5. **Canvas background**: when media doesn't cover the canvas, fill with color, blurred self (downsample + dual-Kawase blur) or image.
6. **Output**: convert to the target format. Preview gets I420 8-bit via compute (§13). Export gets NV12/P010 or RGBA for the encoder. Thumbnails get RGBA8.

### 9.3 Shader system
* WGSL with a small preprocessor (`#include`, `#define`) implemented in Rust. Common library: color, sampling, SDF shapes, noise (hash, value, simplex), blend modes.
* Pipeline cache keyed by (shader, format, blend). Shaders are compiled at startup on a background thread (warm-up) to avoid first-use hitches.
* Effects receive a standard uniform block `{ time_in_clip, clip_duration, progress, resolution, seed, params[] }`.
* **Hot reload** of `assets/effects/*.wgsl` in debug builds.

### 9.4 Quality modes
`Preview(Full | Half | Quarter)` and `Export`. Preview may use proxies, lower-precision blur radii and skip mipmap generation. Export always uses originals and full quality. The UI "Full" button toggles preview quality.

### 9.5 Caching
* The **evaluated layer list** is cached per (snapshot rev, frame index).
* The **rendered preview frame** cache is a small LRU (e.g. 120 frames at preview resolution, held as I420 CPU buffers). Hitting it makes back-and-forth scrubbing instant.
* Invalidation is by snapshot revision plus affected time ranges from `ChangeSet` (only frames intersecting changed clips are invalidated).

### 9.6 Text rendering
* Shaping and layout with `cosmic-text` (BiDi, complex scripts, fallback fonts via `fontdb`, system fonts plus bundled fonts).
* Glyph rasterization with `swash` into a GPU glyph atlas (coverage masks, size-bucketed by device pixel size, LRU).
* Text layer rendering: glyph quads with **per-glyph transforms** (needed for text animations like typewriter, bounce and wave), then fill (solid/gradient), then effects:
  * **Stroke** and **glow**: a distance field of the rendered text mask computed with a GPU jump-flooding pass (resolution-independent, any width).
  * **Shadow**: offset + blur of the mask with color/opacity/angle/distance.
  * **Background box**: rounded rect with padding, opacity, color.
* Text layout is cached per (text clip content+style hash, scale bucket). Re-layout happens only on change.
* Bubble styles: 9-slice image or SDF shapes behind text (bundled set).

---

## 10. Media pipeline (`cl-media`)

### 10.1 Import and probe
* Supported containers: anything FFmpeg demuxes (mp4, mov, mkv, webm, avi, m4a, mp3, wav, flac, ogg, opus, aac). Images: png, jpg, webp, gif (animated), apng, bmp, tiff, heic (if FFmpeg has it), svg (rasterized via `resvg`).
* Probe runs on the job pool (fast, ≤ 50 ms typical). The UI shows the item immediately with a spinner, then the thumbnail.
* Rotation metadata (display matrix) is applied. VFR detection: if VFR, warn in the inspector and conform to project fps when evaluating.
* **Keyframe index**: a background packet scan builds a `(pts → is_keyframe, byte pos)` index cached on disk. It makes seeks accurate and fast.

### 10.2 Decoding
* `DecoderPool` maps `(MediaId, StreamIndex, Variant: Original|Proxy)` to a decoder worker. Up to N decoders stay alive (LRU, default 16). Each worker holds an FFmpeg context with hwaccel attempted in order: VAAPI (`/dev/dri/renderD128`), CUDA, then software (threads = physical cores).
* **Seek strategy**: to fetch frame at source time `s`:
  1. Exact cache hit, return it.
  2. Decoder positioned before `s` and within GOP distance, decode forward.
  3. Otherwise seek to the previous keyframe (from the index) and decode forward, dropping frames until `pts ≥ s` (only converting the needed one).
* **Read-ahead**: during playback the worker decodes ahead into a bounded queue (e.g. 12 frames). For reversed clips it uses GOP-chunked backward decoding (decode GOP forward into a cache, serve in reverse).
* **Frame transfer to GPU**: HW frames → `av_hwframe_transfer_data` to NV12 system memory → `queue.write_texture` into plane textures (R8 + RG8, or R16 + RG16 for 10-bit). Use a pool of persistently allocated staging buffers. *Optimization (P2)*: zero-copy VAAPI→DMA-BUF→Vulkan import via `wgpu-hal` + `ash` external memory, behind a feature flag.
* Images are decoded once and kept as textures (mipmapped). Animated images (GIF/APNG/WebP) are decoded into a frame list with per-frame durations.

### 10.3 Frame caches
* **GPU texture cache**: LRU by bytes, keyed by `(media, variant, pts)`.
* **CPU frame cache**: NV12 buffers, LRU by bytes.
* Both budgets are configurable. Memory pressure triggers eviction of the oldest *non-pinned* frames (frames needed for the current/next render are pinned).

### 10.4 Proxies (CapCut "Proxy")
* When Proxy mode is on (project setting) or a source is ≥ 4K or a long-GOP high-bitrate format, generate a proxy in the background. Format: H.264 all-intra (`-g 1`) or MJPEG at ≤ 960 px wide, AAC audio copy-through not needed (audio always from original).
* Prefer proxies in preview at Half/Quarter quality or when the original can't keep up (measured decode time > frame budget). Export never uses proxies.
* Progress is shown on the media card and as a timeline clip badge.

### 10.5 Thumbnails (filmstrip)
* Timeline filmstrips are generated per media at multiple density levels (mip levels by seconds-per-thumb: 0.25, 1, 4, 16, 64 s) as WebP sprite sheets (row of N thumbs, height 64 px @2x).
* Served via the `cl-media://thumb/{content_hash}/{level}/{sheet}.webp` URI scheme with HTTP caching headers. Generation is priority-queued, visible range first.
* Media-bin poster thumbnails come from 10% into the clip, or the first frame for short clips.

### 10.6 Waveforms
* Peaks are computed once per audio stream: min/max pairs per 256 samples (level 0), then a mip pyramid ×4 per level. Stored as `int8` binary files on disk.
* Served via `cl-media://wave/{hash}/{level}` as raw `ArrayBuffer`. The UI draws from the appropriate level for the current zoom.

---

## 11. Audio engine (`cl-audio`)

* Output via `cpal` (PipeWire/Pulse/ALSA host). Device selection in Settings. Fixed engine rate of 48 kHz f32 stereo. Sources are resampled with `rubato` (sinc, high quality for export, fast for preview).
* **Mixer thread** renders blocks of 512 frames ahead into an `rtrb` ring (target fill ~100 ms during playback, reduced on scrub). Graph per clip: decode → resample → time-stretch (if speed ≠ 1) → gain (volume dB with keyframes, smoothed per sample) → fades (equal-power curves) → pan → voice FX → track gain/mute → master → limiter (true-peak safety, export optional).
* **Time-stretch with pitch preservation**: `signalsmith-stretch` (MIT) or an in-house WSOLA. "Change pitch" (CapCut toggle) means resampling without preservation, which gives a chipmunk effect.
* **Voice changer** (classic DSP presets): Chipmunk, Deep, Robot (ring-mod + vocoder-lite), Echo, Reverb (Freeverb), Megaphone/Telephone (band-pass + saturation), Tremble (vibrato), Synth (pitch quantize lite), Alien (pitch + flanger). Each has 1–2 adjustable params.
* **Loudness normalization**: EBU R128 measurement (`ebur128` crate) per clip in a background job. Normalize applies a static gain to a target (−14 LUFS default, options −23/−16/−14/−9).
* **Scrubbing audio**: while dragging the playhead, play short 40 ms grains at the scrub position (toggle in settings; on by default, like CapCut).
* **Recording voiceover**: `cpal` input stream → WAV written in the project's `recordings/` folder. A count-in of 3 s, a live level meter, and the recording appears on a new audio track at the playhead.
* **Beat markers**: manual (add beat at playhead) plus automatic (classic spectral-flux onset detection with tempo estimate, user-adjustable sensitivity). They are drawn on audio clips and used as snap targets.
* **Master meters**: peak/RMS per channel sent at 30 Hz to the UI (shown in the timeline toolbar or the audio inspector).

---

## 12. Playback engine and A/V sync (`cl-engine`)

* **States**: `Stopped`, `Playing{rate}`, `Scrubbing`, `Seeking`.
* **Master clock**: the audio device clock during playback (frames written minus the latency reported by cpal timestamps). When there is no audio (muted or empty), fall back to a monotonic clock.
* **Scheduler**:
  * On Play, compute the frame sequence `t_k = t0 + k/fps` and request renders ahead (look-ahead window 6–10 frames).
  * Frames are delivered to the UI with their PTS, and the UI presents the frame whose PTS ≤ clock (extrapolated with `performance.now()` from periodic clock sync messages every 250 ms).
  * Late frames are dropped, never stalled. Drop statistics are reported to a debug overlay (toggle `Ctrl+Shift+Alt+D`).
* **J/K/L shuttle**: rates −8, −4, −2, −1, 0, 1, 2, 4, 8. Audio is pitch-preserved up to 2×, then muted.
* **Seek/scrub**: coalesce rapid seeks, render only the latest request, cancel in-flight decodes that are no longer needed.
* **Range/loop playback**: play the in/out range (`I`/`O`, `Shift+Space` to play range), loop toggle.
* **Media preview mode**: clicking a media-bin item previews the source in the player (separate source timeline, like CapCut). Adding then inserts the in/out range.

---

## 13. Preview transport (Rust → WebView)

* **Producer**: the render thread outputs the composite to `Rgba16Float`. A compute shader converts it to I420 (BT.709 limited range, sRGB transfer) in a storage buffer with 256-byte aligned rows. It copies to one of 3 rotating `MAP_READ` staging buffers. After `map_async` completes, it copies into a pooled `Bytes` frame packet: a header (`magic, seq, pts_flicks, w, h, strides[3], flags`) followed by the Y, U and V planes.
* **Transport**: the Phase 0 benchmark (`cutline-cli bench transport` + a JS harness page) chooses between:
  * (a) Tauri custom URI scheme `cl-frame://next?after=<seq>` (async responder, long-poll).
  * (b) `tauri::ipc::Channel` with raw `InvokeResponseBody::Raw` payloads.
  * (c) A localhost WebSocket bound to 127.0.0.1 on an ephemeral port with a 256-bit random token passed via an initialization command, so other local processes can't connect.

  Record the results in `docs/adr/0007-preview-transport.md`.
* **Consumer (UI)**: a `FramePresenter` class keeps a ring of up to 8 decoded packets. Each `requestAnimationFrame`, it selects the frame for the current clock and uploads three planes with `texSubImage2D` to preallocated `R8` textures (`UNPACK_ALIGNMENT` = 1 or matching strides). It draws a full-quad shader (YUV→RGB). If the needed frame isn't there, it keeps the last frame and never shows a blank.
* **Resolution policy**: preview resolution = min(player viewport physical px, canvas resolution) × quality factor. On resize, debounce 100 ms and inform the renderer. Fullscreen uses screen resolution capped at canvas resolution.
* **Overlay layers**: selection bbox, handles, safe-zone guides, snapping guides and crop UI are drawn by the UI (SVG/Canvas over the WebGL canvas) from evaluated transforms sent with each paused frame (or computed in TS from the mirrored model with the shared evaluation logic for the selected clip). They are never baked into frames.

---

## 14. Export pipeline (`cl-export`)

* **Settings** (mirroring the CapCut dialog):
  * Name; Export to (folder picker via `tauri-plugin-dialog`).
  * Video ☑:
    * Resolution: 480p, 720p, 1080p, 2K (1440p), 4K (2160p). Short side for vertical canvases; aspect follows the canvas.
    * Bit rate: Lower / Recommended / Higher / Custom (kbps, CBR/VBR). Recommended derives from resolution×fps×codec (e.g. H.264 1080p30 ≈ 10 Mbps).
    * Codec: H.264, HEVC (H.265), AV1, ProRes 422 HQ (mov only).
    * Format: mp4 / mov (+ webm when VP9/AV1).
    * Frame rate: 23.976, 24, 25, 29.97, 30, 50, 59.94, 60.
    * Color space: Rec.709 SDR.
  * Audio ☑: format AAC (in mp4/mov), MP3, WAV, FLAC (audio-only export when video is unchecked). Sample rate 44.1/48 kHz, bitrate 128–320 kbps.
  * Extras: Export GIF (palettegen/paletteuse quality, max 30 fps, size presets). Export still frame (PNG/JPEG at current playhead). Export selected clips (context menu). Export captions (SRT).
* **Encoder selection**: try HW (`h264_vaapi`/`hevc_vaapi`/`av1_vaapi`, `h264_nvenc`/`hevc_nvenc`/`av1_nvenc`) with a 1-frame test encode at startup (cached capability probe). Fall back to `libx264` (preset `medium`, `-tune film`), `libx265`, `libsvtav1`, `prores_ks`. A user toggle in Settings controls hardware encoding.
* **Pipeline**: renderer (Export quality, originals) → GPU NV12 conversion → readback → encoder thread (bounded queue, 8 frames) → muxer. The audio mixer renders the full range offline (high-quality resampler) → encoder. Interleave by DTS. Write `+faststart` for mp4.
* **Size estimate**: (video_bitrate + audio_bitrate) × duration. Shown live in the dialog.
* **Progress**: an event every 250 ms (percent, fps, ETA, current preview thumbnail). Cancel deletes the partial file. Success shows "Open folder" and "Play".
* Editing is disabled during export (modal), matching CapCut. Architecture allows background export later (export uses its own snapshot).
* Output validation in tests: `ffprobe` the result for duration ±1 frame, stream params and A/V offset.

---

## 15. Frontend architecture

* **Tooling**: Vite, SolidJS, TypeScript (strict), ESLint (typescript-eslint strict), Prettier, Vitest. No heavyweight component library. Our own design-system primitives in `components/`, with CSS Modules + CSS variables in `styles/tokens.css`. Icons: `lucide` (ISC license) supplemented with custom SVGs for timeline tools.
* **State**:
  * `projectStore`: SolidJS `createStore` mirror of the Rust project, updated by `ProjectPatch` events with revision checking. Normalized: `tracks`, `clipsById`, `mediaById`.
  * `uiStore`: selection, active panels/tabs, timeline viewport (zoom = px per second, scrollX/Y), tool, toggles (magnet/snap/linkage/axis), hover, drag state.
  * `playbackStore`: playing, playhead time (updated at display rate from the clock without causing store churn; read via a signal throttled to rAF), duration.
  * Derived values use `createMemo`. Avoid broad reactive dependencies in hot paths. The timeline canvas reads stores imperatively inside its render loop.
* **Command & keymap system**: a central registry `registerCommand({ id, title, category, defaultKeys, when, run })`. `when` contexts include `timelineFocus`, `playerFocus`, `textEditing`, `dialogOpen`. Keymap is JSON, user-overridable, with conflict detection. Menus, context menus, toolbar buttons and shortcuts all invoke registry commands, giving one code path.
* **IPC layer**: generated `bindings.ts` (tauri-specta) wrapped by `core/ipc` with typed helpers, error mapping (toasts) and request coalescing for high-frequency calls (seek, slider updates via rAF throttle).
* **Interaction model for continuous edits** (sliders, gizmo, drags): send `begin_transaction`, then throttled `set_clip_props` (≤ 1 per frame), then `commit_transaction`. The preview re-renders after each update at Preview quality.
* **Timeline renderer** (`features/timeline/render/`):
  * Three stacked canvases: `background` (track lanes, ruler ticks), `content` (clips, thumbnails, waveforms, transitions, keyframes), `overlay` (playhead, skimmer, selection marquee, snap guides, drag ghost).
  * Only dirty layers redraw. Visible-range culling uses a per-track interval index (sorted arrays + binary search).
  * Thumbnails: `ImageBitmap` cache (LRU by count/bytes) fetched from the thumb URI scheme, selecting the mip level by zoom.
  * Waveforms: drawn from `Int8Array` peaks as vertical min/max lines, cached per (clip, level, tile) in offscreen canvases (tile width 512 px).
  * Text measurement cached.
  * Interaction state machine (XState-like hand-rolled reducer): Idle → Hover → PressClip → DragMove | TrimStart | TrimEnd | Marquee | ScrubRuler | DragPlayhead | SplitTool… Hit testing uses an R-tree-lite or per-track binary search.
  * Snapping engine: collect candidate times (playhead, clip edges, markers, beats) in the visible window, choose the nearest within a threshold in px, and draw a snap guide.
  * Placement preview: a TS port of the Rust placement rules (magnet, overlay track selection, ripple) shares JSON test vectors generated by `cl-model` tests (`ui/tests/vectors/*.json`), so both implementations agree.
* **Player presenter** (`features/player/`): WebGL2 YUV presenter, transform gizmo (SVG overlay: bbox, corner scale handles, rotate handle, center snapping guides with magenta lines, safe zones), crop overlay, mask overlay (draggable shape handles, feather handle), text inline editing (double-click a text layer to open a positioned `contenteditable` overlay).
* **Virtualized grids** for asset panels (only visible cards mounted). Hover previews for effects/transitions use small pre-rendered animated WebP previews generated at first run by the renderer from a bundled sample image (`assets/preview-source.jpg`) and cached.
* **i18n**: all strings via `t('key')` with `en` as the initial locale.
* **Accessibility**: keyboard focus management, ARIA roles on menus/tabs/dialogs, visible focus rings.

---

## 16. UI specification (panel by panel)

Match the screenshots' proportions. Default split: top area 55% height, timeline 45%. Top columns are left 36%, player 34%, inspector 30%. All splitters are draggable, and sizes are persisted per layout.

### 16.1 Top bar
* Left: app icon and name, `Menu ▾`:
  * File: New project, Open…, Import media…, Save (forces autosave), Export…, Back to home, Quit.
  * Edit: Undo, Redo, Cut, Copy, Paste, Delete, Select all.
  * View: Layouts, Zoom, Show safe zones.
  * Settings…
  * Help: Shortcuts, About.
* Autosave status: "✓ Auto saved: HH:MM:SS", "Saving…" or "⚠ Save failed" (click for details).
* Center: project name (click to rename inline).
* Right: layout switcher `⊞▾` (Default, Media-focused (bigger left panel), Player-focused (bigger player), Inspector-focused, Vertical video (tall player)), `Shortcuts` (opens the keymap dialog), `Export` (accent), window controls (Tauri `decorations: false` with custom controls and drag region; respects `prefers-reduced-motion`; double-click maximizes).

### 16.2 Left panel tabs and sub-navigation
| Tab | Sub-nav | Content |
|---|---|---|
| **Import (Media)** | Device ▸ Media / Subprojects; Your presets | Empty state: big "＋ Import · Videos, audios, and images" drop zone. Otherwise a media grid with a toolbar (Import button, search, filter: All/Video/Audio/Image, sort: Name/Date/Duration/Type, view: grid/list, thumbnail size). Cards show an "Added" badge when used on the timeline, duration and a missing-media warning. Right-click: Reveal in file manager, Relink, Remove, Create proxy, Properties. |
| **Audio** | Music (local library = imported audio), Sound effects (bundled), Extract audio (pick a video file → audio media), Recordings | List rows: cover, title, duration, ★ favourite, `＋` add. Click to preview audio (mini player row). |
| **Text** | Add text ▸ Default / Presets; Effects (text style presets); Text template (bundled multi-layer templates); Local captions (import SRT/VTT/LRC) | "Default text" card; preset style cards rendered via the engine. |
| **Stickers** | Categories (Emoji, Shapes, Arrows, Badges, Animated, Imported) | Grid; import own images/GIF/APNG/WebP. |
| **Effects** | Video effects ▸ Trending, Basic, Blur, Lens, Retro, Light, Glitch, Distortion, Party, Nature; Favourites | Grid with animated hover previews. Search. Drag onto a clip (clip-scoped) or onto the timeline (effect track clip). |
| **Transitions** | Trending, Basic, Camera, Blur, Slide, Wipe, Mask, Glitch, Light, 3D | Drag between two clips, or click `＋` to add at the nearest cut to the playhead. |
| **Captions** | Add captions (manual), Import captions (SRT/VTT/LRC), Templates (caption styles) | Manual mode: a caption list editor (time-coded lines; Enter splits, Ctrl+Enter newline). |
| **Filters** | Featured, Life, Food, Movies, Retro, Mono, Night, Imported LUTs | Grid with live thumbnail of the selected clip's frame through each filter (rendered on demand at 96 px, cached). |
| **Adjustment** | Custom adjustment presets (user "Save as preset"), "Add adjustment layer" | Adds an adjustment clip spanning 5 s at the playhead. |

### 16.3 Player
* Header "Player". `≡` menu: preview quality (Full/Half/Quarter), safe zones, grid overlay (rule of thirds), background checkerboard, snapping guides on/off, show/hide toolbar.
* Canvas: letterboxed. Wheel zoom in the player (Ctrl+wheel) with pan (Space+drag). `⊙` resets to fit.
* Footer: `current` (accent) / `total` timecodes (click to type a timecode to jump), frame-grid toggle, ▶/⏸, `Full` (quality toggle), `⊙` (fit), `Ratio` (dropdown of canvas presets; selecting one triggers SetProjectSettings, with clips re-fitted per the "keep scale" rule), `⤢` fullscreen (Esc to exit).
* Direct manipulation: click a layer to select it (topmost hit-tested via evaluated transforms + alpha bbox). Drag moves it. Corner handles scale (Shift = free aspect if uniform). The rotate handle rotates (Shift = 15° steps). Snapping to canvas center/edges and other layers' edges, with magenta guides. Arrow keys nudge 1 px (Shift = 10 px) when player-focused.

### 16.4 Inspector (right panel)
Generic **PropertyRow** component: label, control (slider + number field with scrub-drag, unit suffix such as %, °, dB, s), `↺` reset, keyframe `◇` (filled if a keyframe is at the playhead, half if animated elsewhere), `‹ ›` prev/next keyframe. Section headers have collapse carets and an enable checkbox where applicable (Blend, Stabilize, Chroma key, …).

* **Details** (no selection): Name, Path, Aspect ratio, Resolution, Color space, Frame rate, Imported media (Stay in original location / Copy to project), Proxy (on/off), Arrange layers (on/off), `Modify` (project settings dialog).
* **Video tab**:
  * *Basic*: Transform (Scale %, Uniform scale toggle, Position X/Y px, Rotate °, alignment buttons: left/center-h/right/top/center-v/bottom + fit/fill), Blend (mode dropdown, Opacity %), Canvas/background (none/color/blur/image), Crop button (opens crop mode), Stabilize (P2), Flip/Mirror buttons.
  * *Mask*: shape grid (None, Split/Linear, Mirror, Circle, Rectangle, Heart, Star). Params: Position, Rotation, Size (W/H), Feather, Round corners (rect), Invert toggle. All animatable.
  * *Chroma key* (CapCut puts it under Remove BG; ours is a sub-tab "Cutout" with **Chroma key** only): color picker (eyedropper in player), Intensity, Shadow, Edge feather, Spill removal.
* **Audio tab** (video with audio, or audio clip "Basic"): Volume dB (−∞ … +20, keyframable), Fade in s, Fade out s, Normalize loudness (toggle + target), Pan, Voice changer (grid of presets + params), Beats (add/clear/auto-detect).
* **Speed tab**: *Normal*: Speed × (0.1–100, log slider), Duration (editable, recomputes speed), Change pitch toggle. *Curve*: preset grid (None, Custom, Montage, Hero, Bullet, Jump cut, Flash in, Flash out) and a **curve editor** (x = clip progress, y = speed 0.1×–10× log scale, draggable beat points, add/remove points, resulting duration displayed). *Smooth slow-mo* (frame blending toggle; optical flow P2). Reverse toggle.
* **Animation tab**: `In / Out / Combo` segments with a preset grid (None, Fade in, Zoom in 1/2, Zoom out, Slide left/right/up/down, Rotate, Spin, Bounce, Shake, Swing, Pop, Blur in, Flip, Wobble, …) and a Duration slider. In+Out are exclusive with Combo.
* **Adjustment tab**:
  * *Basic*: LUT (dropdown of bundled + imported .cube, Intensity), Temperature, Tint, Saturation, Exposure, Contrast, Highlights, Shadows, Whites, Blacks, Brilliance, Sharpen, Clarity, Vignette, Fade, Grain. Each −100…100 or 0…100.
  * *HSL*: 8 color swatches (Red, Orange, Yellow, Green, Cyan, Blue, Purple, Magenta), each with Hue/Saturation/Lightness.
  * *Curves*: channel tabs (Luma/RGB, R, G, B), cubic spline editor (monotone), add/remove points, reset.
  * *Color wheel*: Lift/Gamma/Gain/Offset wheels with luminance sliders.
  * Footer: `Save as preset`, `Apply to all` (all clips on the main track).
* **Text tab** (§17.6), **Sticker** (transform, opacity, animation), **Effect clip** ("Special effects": Name, params from manifest), **Filter clip** (filter, intensity), **Transition** (selected transition chip: kind, duration, Apply to all).
* **Keyframe graph panel** (`Alt+K`): a dockable panel above the timeline showing curves of the selected clip's animated properties, with bezier handle editing and easing presets.

### 16.5 Timeline
* Toolbar as in §1.1. Disabled states depend on selection. Tooltips show the shortcut.
* Track headers (width 120 px): type icon, lock, eye (visual tracks), speaker (audio-capable), `…` menu (rename, delete track, add track above/below, solo (audio)). The main track header has a **Cover** button that opens the cover dialog (pick a frame from the timeline or import an image, plus optional text overlay).
* Ruler: adaptive tick intervals (frames → seconds → minutes) by zoom. Labels `|00:10`. Double-click on the ruler adds a marker. Drag scrubs.
* Markers: colored flags on the ruler. Double-click edits label/color.
* Clip rendering:
  * Header strip: name + duration (`00:00:26:02`), badges (speed `2.0x`, reversed ⟲, effects ✦, muted 🔇, proxy ▫, missing ⚠), filmstrip, waveform lane for embedded audio, keyframe diamonds (when selected), fade handles on audio (drag top corners to set fades).
  * Transition chips at cuts (click to select, drag edges to change duration).
  * Disabled clips are dimmed/hatched.
* Zoom: Ctrl+wheel anchored at the cursor, slider, `Shift+Z` fit. Horizontal scroll: wheel/Shift+wheel/Alt+wheel. Vertical scroll for tracks: wheel when not over the ruler. Smooth (inertial) zoom/scroll rendered at display rate.
* Drag-and-drop from asset panels: show a drop ghost with the track-insertion indicator line (new track above/below) and the main-track insertion point when the magnet is on.
* Playhead auto-follow (page scroll) during playback.

### 16.6 Dialogs
Export (§14), Project settings (`Modify`), Shortcuts editor (search, categories, click-to-rebind, conflict warnings, reset all, presets: "Cutline default", "Premiere-like", "Final Cut-like"), Settings (General: draft location, autosave interval, language, theme(dark only P0); Performance: GPU adapter, HW decode, HW encode, preview quality default, proxy auto-generate threshold, cache location/size + Clear; Audio: output/input devices, scrubbing audio; Editing: default image duration (5 s), default transition duration (0.5 s), snapping threshold), Relink media, About (licenses list).

### 16.7 Home screen
A grid of projects (cover thumbnail, name, duration, modified date). A big "＋ Create project" tile. Search, sort and a right-click menu (rename, duplicate, delete with confirmation, reveal in folder). Drag-dropping media onto the home screen creates a project with it.

---

## 17. Feature specifications (detailed)

### 17.1 Clip editing operations
* **Trim**: drag clip edges. Limits come from media handles (unlimited for images/text/stickers). Magnet ON on main track = ripple trim. `Alt`-drag = roll edit between adjacent clips. `Ctrl+Alt` drag inside the clip = slip.
* **Move**: drag. Cross-track by vertical drag. Main track ↔ overlay conversion when dragged above/below. Multi-select moves together (groups are always moved together).
* **Split / Delete left / Delete right / Delete / Ripple delete** as in §8.
* **Freeze frame**: insert a 3 s still of the current frame at the playhead, splitting the clip (CapCut behavior).
* **Reverse**: background job pre-decodes into a reverse-friendly cache (or the proxy). The clip shows progress.
* **Mirror** (flip H), **Rotate** (90° steps), **Crop** (crop mode in player: ratio presets Free/16:9/9:16/1:1/4:3/3:4/2.35:1, rotate/straighten slider, reset).
* **Replace clip**: choose media and keep timeline duration and all attributes. If the new media is too short, warn and offer to shorten.
* **Copy/Paste attributes**: choose which groups to paste (Transform, Blend, Mask, Adjustment, Filter, Effects, Animation, Speed, Audio).
* **Group** (Ctrl+G) / **Compound clip** (Alt+G; nested timeline, double-click to enter, breadcrumb to exit, Alt+Shift+G to explode).
* **Separate audio** / **Extract audio**: creates a linked audio clip on an audio track and mutes the video's embedded audio. Link toggling keeps them selected/moved together.
* **Deactivate clip** (V): excluded from render and mix, drawn dimmed.
* **Export selected clips**: export only the selected range/clips with the current export settings.

### 17.2 Keyframes
* Every `Animatable` property supports keyframes. The inspector diamond toggles a keyframe at the playhead. Changing a value when the property already has keyframes auto-creates/updates a keyframe at the playhead (CapCut behavior).
* Interpolation: Linear default; easing presets (ease in/out/in-out, quad/cubic/expo/back/elastic/bounce). Bezier in the graph editor. Position supports spatial bezier paths (P1, motion path drawn in the player with draggable tangent handles).
* Timeline: diamonds on the selected clip. Drag to retime. Alt+drag to duplicate. Delete key removes the selected keyframe(s).

### 17.3 Transitions
* Duration 0.1 s – 5 s (default 0.5 s), centered on the cut and requiring handles on both sides. If handles are insufficient, the maximum duration is clamped (show the limit in the slider). "Apply to all" applies it to every cut on the track.
* Easing curve param per transition.

### 17.4 Masks
Shapes are evaluated as SDFs in a shader: linear (half-plane), mirror (band), circle/ellipse, rectangle (rounded), heart, star (5-point, inner radius param). Parameters: center, size, rotation, feather (px, gaussian-like via SDF smoothstep), round corners, invert. Draggable overlay handles in the player.

### 17.5 Chroma key
Key color (eyedropper on the player). Intensity (distance threshold in CbCr), Shadow (luma preservation), Edge softness, Spill suppression (desaturate key hue near edges). Optional "view matte" debug toggle.

### 17.6 Text
* **Basic**: content (multiline; per-character styling P2), font family (bundled + system, searchable with preview), font size, style (Bold, Italic, Underline), case (Default, UPPER, lower, Title), color (picker with eyedropper and swatches, opacity), character spacing, line spacing, alignment (left/center/right; vertical top/middle/bottom), Transform (scale, position, rotation), opacity.
* **Stroke**: on/off, color, width. **Background**: on/off, color, opacity, roundness, padding (height/width). **Shadow**: on/off, color, opacity, blur, distance, angle. **Glow** (P1): color, intensity, radius.
* **Presets/Effects**: ~40 bundled style presets (combinations of fill/gradient/stroke/shadow/glow).
* **Bubble**: ~12 bundled shapes.
* **Animation**: In/Out/Loop presets (Fade, Typewriter, Pop up, Slide in L/R/U/D, Zoom, Blur in, Wave, Bounce, Shake, Flicker, Rotate, Spring, Letter-by-letter rise, Glitch…), each with duration (loop: speed).
* **Text templates**: bundled multi-layer templates (JSON: layers with text/style/animation timings), editable per paragraph as in screenshot 2 ("The 1 paragraph…").
* Default text duration 3 s. Snap to the canvas center on drag.

### 17.7 Captions
A caption track holds `CaptionClip`s (each a text segment with shared track-level style + per-clip overrides). Captions panel list editor: time, text, add/merge/split/delete, find/replace. Batch style editing applies to all captions on the track. Import/export SRT, VTT, LRC (encoding detection via `chardetng`).

### 17.8 Stickers
Static (PNG/SVG) and animated (GIF/APNG/WebP) stickers. Clips have transform/opacity/animation. Default duration 3 s. Import adds to the "Imported" category (copied into `~/.local/share/cutline/stickers/`).

### 17.9 Effects, filters, adjustments as timeline clips
Effect, Filter and Adjustment clips live on their own tracks above the main track. They apply to everything beneath them in the composite during their time range. Dropping an effect onto a specific clip instead adds it to that clip's effect stack (CapCut "apply to clip" behavior). The inspector shows the stack with reorder/enable/delete.

### 17.10 Speed
* Constant speed: duration = source_duration / rate. Audio is pitch-preserved unless "Change pitch".
* Curve speed: speed function `r(p)` (p = output progress 0..1, monotone cubic through points). Source time = ∫ r. Precompute an integral lookup table (1024 samples) per clip for O(1) evaluation. Presets are defined as point lists.
* Duration and keyframes: keyframe times are in *output* time (clip-relative), so they stay where the user placed them.

### 17.11 Canvas, ratio and background
Changing ratio re-fits clips with "fit" scaling while preserving relative transforms. Background fill applies to all clips without their own coverage (CapCut "Canvas": color, blur 1–4 levels, image/pattern).

---

## 18. Keyboard shortcuts (default keymap)

All bindings are rebindable (§16.6). `Ctrl` → `Cmd` mapping is unnecessary (Linux only), but keep the abstraction (`Mod`).

| Category | Action | Default |
|---|---|---|
| General | New project | Ctrl+N |
| | Import media | Ctrl+I |
| | Save (force autosave) | Ctrl+S |
| | Export | Ctrl+E |
| | Undo / Redo | Ctrl+Z / Ctrl+Shift+Z (also Ctrl+Y) |
| | Cut / Copy / Paste | Ctrl+X / Ctrl+C / Ctrl+V |
| | Duplicate | Ctrl+D |
| | Select all / Deselect | Ctrl+A / Esc (also Alt+X) |
| | Copy attributes / Paste attributes | Ctrl+Shift+C / Ctrl+Shift+V |
| | Settings | Ctrl+, |
| | Shortcuts panel | Ctrl+/ |
| | Back to home | Ctrl+Alt+Q |
| | Quit | Ctrl+Q |
| Playback | Play / Pause | Space |
| | Play range (in→out) | Shift+Space |
| | Shuttle reverse / stop / forward | J / K / L (repeat to accelerate) |
| | Previous / next frame | ← / → |
| | Back / forward 5 frames | Shift+← / Shift+→ |
| | Previous / next edit point | ↑ / ↓ |
| | Go to start / end | Home / End |
| | Set in / out point; clear | I / O; Alt+X clears range |
| | Fullscreen preview / exit | Ctrl+Shift+F / Esc |
| | Fit preview to window | Alt+Shift+Z |
| Editing | Split at playhead | Ctrl+B |
| | Split all tracks | Ctrl+Shift+B |
| | Delete left / right of playhead | Q / W |
| | Delete | Delete / Backspace |
| | Ripple delete | Shift+Delete |
| | Select tool / Split (blade) tool | A / B |
| | Deactivate / activate clip | V |
| | Group / Ungroup | Ctrl+G / Ctrl+Shift+G |
| | Create compound clip / Undo compound | Alt+G / Alt+Shift+G |
| | Separate (extract) audio | Ctrl+Shift+S |
| | Freeze frame | *(unbound; toolbar + context menu)* |
| | Speed panel / Curve speed | Ctrl+R / Shift+B |
| | Volume +/− 1 dB (selected clip) | Ctrl+Alt+. / Ctrl+Alt+, |
| | Nudge clip left / right 1 frame | Alt+← / Alt+→ |
| | Move clip to track above / below | Alt+↑ / Alt+↓ |
| | Select clips left / right of playhead | [ / ] |
| | Select clip under playhead on selected track | Shift+X |
| | Add text | Ctrl+T |
| Timeline toggles | Main track magnet | P |
| | Auto snapping | N |
| | Linkage | ` (backquote/tilde) |
| | Preview axis (skimming) | S |
| Zoom/Nav | Zoom in / out | Ctrl+= / Ctrl+− (Ctrl+wheel) |
| | Fit timeline | Shift+Z |
| | Horizontal scroll | Shift+wheel / Alt+wheel |
| Markers | Add marker | M |
| | Add marker and edit | Alt+M |
| | Next / previous marker | Shift+M / Alt+Shift+M |
| Keyframes | Toggle keyframe graph panel | Alt+K |
| | Add keyframe (all transform props, selected clip) | Shift+= |
| | Previous / next keyframe | Alt+J / Alt+L |
| | Delete selected keyframes | Delete (when keyframe focused) |
| Text/Captions | Confirm edit / leave text box | Ctrl+Enter / Esc |
| | Split caption at cursor | Enter (captions list) |
| | New line in caption | Shift+Enter |
| Player | Nudge layer 1 px / 10 px | Arrows / Shift+Arrows (player focus) |
| | Temporarily disable snapping | hold Ctrl while dragging |
| Debug | Performance overlay | Ctrl+Shift+Alt+D |

Notes: Freeze frame is unbound by default. Volume nudge uses Ctrl+Alt+. / Ctrl+Alt+, so it does not shadow Settings (Ctrl+,). Keymap conflict detection must reject duplicate bindings within overlapping `when` contexts.

---

## 19. IPC API surface (tauri commands, generated TS)

```
// project lifecycle
list_projects() -> Vec<ProjectMeta>
create_project(name?, settings?) -> ProjectSnapshot
open_project(id) -> ProjectSnapshot
close_project()
rename_project(id, name) / duplicate_project(id) / delete_project(id)
get_project_snapshot() -> ProjectSnapshot

// editing
apply_command(cmd: Command) -> ApplyResult { rev, changes }      // also emitted as event
begin_transaction(label) / commit_transaction() / rollback_transaction()
undo() / redo() -> ApplyResult
validate_placement(query) -> PlacementResult                        // optional server-side check

// media
import_media(paths) -> Vec<MediaId>          // async; progress via events
media_poster_url(id) -> String
relink_media(id, path)
extract_audio(media_id) -> MediaId
generate_proxy(media_id) / cancel_job(job_id)

// playback & preview
preview_configure({ width, height, quality, transport })
play({ rate }) / pause() / seek({ time, mode: Exact|Scrub }) / set_loop(range?)
source_preview(media_id | none)
get_frame_info_at(time) -> EvaluatedLayers   // transforms for gizmo overlays

// audio
list_audio_devices() / set_audio_device(id)
start_recording(track_hint) / stop_recording() -> ClipId
detect_beats(clip_id, sensitivity) / measure_loudness(clip_id)

// export
probe_encoders() -> EncoderCaps
estimate_export(settings) -> { bytes, duration }
start_export(settings) -> JobId / cancel_export(job_id)
export_frame(time, path, format) / export_captions(track_id, format, path)

// assets & settings
list_assets(kind) -> Vec<AssetInfo>          // effects, transitions, filters, fonts, stickers, text presets, anims
import_lut(path) / import_sticker(paths)
get_settings() / set_settings(patch) / get_keymap() / set_keymap(map)
```

**Events** (Rust → UI): `project_patch`, `job_progress {job_id, kind, progress, eta}`, `media_updated`, `playback_state`, `clock_sync {time, at_instant}`, `audio_meters`, `export_progress`, `autosave_status`, `error_toast`.

Frames, thumbnails and waveforms go through the dedicated binary channels (§13, §10.5/10.6), never JSON.

---

## 20. Built-in content (original, license-clean)

We cannot ship CapCut's assets. Author our own:

* **Video effects (≥ 40 WGSL)**:
  * Blur: Gaussian, Zoom blur, Radial blur, Motion blur, Tilt-shift.
  * Lens: Fisheye, Vignette, Chromatic aberration, Lens distortion, Bokeh-glow.
  * Retro: Old TV (scanlines + noise + vignette + flicker), VHS (tracking lines, chroma bleed), Film grain, Super 8 (gate weave + dust), Sepia, Black & white, Retro DV (date stamp).
  * Light: Light leak (procedural), Lens flare (procedural), Glow/Bloom, Flash, Strobe, Rainbow sweep.
  * Glitch: RGB split, Block glitch, Pixel sort-lite, Digital noise, Shake + RGB.
  * Distortion: Wave, Swirl, Ripple, Bulge/Pinch, Kaleidoscope, Mirror (2/4-way), Pixelate, Mosaic, Halftone, Posterize, Edge detect, Sketch, Invert.
  * Party/Nature: Snow, Rain, Sparkles, Confetti, Hearts (procedural particles in shader), Fireworks-lite.
  * Basic: Zoom lens (ken burns), Shake, Opening (open from black/blur), Closing.

  Each has 1–4 params (Speed, Intensity, Size, Color…) and a manifest with category, name, default duration and preview spec.
* **Transitions (≥ 30)**: Mix/Dissolve, Dip to black, Dip to white, Wipe (L/R/U/D, diagonal), Slide (L/R/U/D), Push (L/R/U/D), Zoom in, Zoom out, Cross zoom, Spin, Rotate 3D, Cube, Flip, Blur, Circle open/close, Clock wipe, Heart wipe, Star wipe, Pixelate, Glitch, Flash, Burn, Ripple, Swirl, Squeeze, Doorway, Mosaic, Film roll, Luma wipe (from bundled grayscale gradient maps).
* **Filters (≥ 36 LUTs)**: generated procedurally by a Rust build tool (`cl-assets/bin/gen_luts.rs`) from parametric color recipes (split-toning, curves, saturation, hue shifts) into 33³ `.cube` files, grouped Featured/Life/Food/Movies/Retro/Mono/Night. User `.cube` import (sizes 17–65).
* **Clip animations**: ≥ 20 In, ≥ 20 Out, ≥ 15 Combo presets as declarative keyframe curves (JSON).
* **Text**: ≥ 40 style presets, ≥ 20 animation presets, ≥ 10 templates, ≥ 12 bubbles.
* **Fonts** (SIL OFL, bundled under `assets/fonts/` with license files): Inter, Roboto, Montserrat, Poppins, Oswald, Bebas Neue, Anton, Lobster, Pacifico, Playfair Display, Dancing Script, Permanent Marker, Noto Sans (+CJK subset optional download *excluded*; rely on system Noto CJK if installed). If downloading fonts isn't possible in the build environment, start with system fonts plus whatever is present and leave a `scripts/fetch-fonts.sh` (from Google Fonts GitHub repos).
* **Stickers**: OpenMoji (CC BY-SA 4.0) or Noto Emoji (Apache-2.0/OFL) subset (~300) + our own SVG shapes/arrows/badges. Show attribution in About.
* **Sound effects**: ~20 procedurally synthesized SFX (whoosh, pop, click, swoosh, ding, rise, impact, typing, camera shutter, notification) generated by `cl-assets/bin/gen_sfx.rs` into `.ogg`/`.wav`.
* **Third-party license manifest**: `cargo about` + `license-checker` for npm → About dialog.

---

## 21. Testing and quality strategy

### 21.1 Rust
* Unit tests per module. **Property tests (`proptest`)** for `cl-model`: random command sequences preserve invariants (§7), undo/redo round-trips, serialization round-trips.
* **Golden-image tests** for `cl-render`: deterministic scenes (`tests/scenes/*.json` + generated test media via FFmpeg `testsrc2`, `smptebars`, sine tones) rendered headless on the available adapter (fallback: wgpu GL/llvmpipe). Compare to goldens with tolerance (PSNR ≥ 40 dB or per-pixel ΔE threshold). `UPDATE_GOLDENS=1` regenerates.
* **Media tests**: generated fixtures (H.264/HEVC/VP9/AV1/ProRes; VFR; rotated; 10-bit; image sequences). Assert frame-accurate seeking (decode frame N == frame N of a sequential decode by checksum).
* **Audio tests**: mixing math, fades, resampler accuracy (SNR), time-stretch duration accuracy, loudness ±0.5 LU.
* **Export tests**: `cutline-cli export`, then `ffprobe` validation (duration, codec, fps, resolution, A/V offset ≤ 1 frame).
* **Benchmarks (`criterion`)**: timeline evaluation, command apply, render frame (1080p, N layers), I420 conversion + readback, transport throughput.
* `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo deny` (licenses/advisories), `cargo nextest`.

### 21.2 Frontend
* Vitest unit tests: store patching, keymap resolution/conflicts, timecode formatting/parsing, snapping engine, placement rules (shared vectors with Rust), timeline hit testing, layout math.
* Component tests (`@solidjs/testing-library`) for PropertyRow, Slider/NumberField scrubbing, Tabs, Menus.
* A **mock IPC backend** (`ui/src/core/ipc/mock.ts`) lets the UI run in a plain browser (`pnpm dev:mock`) for fast iteration and tests.
* E2E (P1): `tauri-driver` + WebdriverIO against the real app (WebKitWebDriver): import fixture → split → export → assert file.

### 21.3 Performance tests
* A "stress project" generator (`cutline-cli gen-stress --clips 1000 --tracks 20`) with automated timeline frame-time measurement via a debug IPC hook (UI reports p50/p95 frame times while auto-scrolling/zooming).
* Playback drop counter test (headless: engine runs against a fake clock and records late frames).

### 21.4 CI
GitHub Actions workflow (Ubuntu + Fedora container): Rust fmt/clippy/test, UI lint/typecheck/test/build, bindings-up-to-date check, `tauri build` artifact.

### 21.5 Definition of done (each feature)
Implemented in Rust + UI, unit tested, documented in `docs/` where non-obvious, no clippy/eslint warnings, no perf budget regression, keyboard accessible.

---

## 22. Build, tooling, packaging

* Rust stable (pinned via `rust-toolchain.toml`), edition 2024. Workspace-level dependency versions in `[workspace.dependencies]`.
* Key crates (verify latest compatible versions at implementation time): `tauri` 2.x, `tauri-specta`/`specta` (v2 line), `tauri-plugin-dialog`, `tauri-plugin-fs`, `tauri-plugin-opener`, `wgpu` 30.x, `glam`, `bytemuck`, `ffmpeg-next` 9.x, `cpal`, `rubato`, `rtrb`, `ebur128`, `cosmic-text`, `swash`, `fontdb`, `resvg`, `image`, `webp`, `serde`/`serde_json`, `uuid` (v7), `indexmap`, `arc-swap`, `crossbeam-channel`, `rayon`, `tokio`, `tracing` + `tracing-subscriber` (+ file appender in `~/.local/state/cutline/logs`), `thiserror`, `anyhow`, `xxhash-rust`, `notify` (asset hot reload, dev only), `proptest`, `criterion`, `insta` (snapshot tests).
* UI: `vite`, `solid-js`, `@solidjs/router` (home vs editor), `typescript`, `vitest`, `@solidjs/testing-library`, `eslint`, `prettier`, `lucide-solid`.
* Release profile: `lto = "thin"`, `codegen-units = 1`, `panic = "abort"` for the app binary. Debug builds use `opt-level = 1` for our crates and `opt-level = 3` for dependencies (media/render code is too slow unoptimized).
* **Packaging**:
  * Flatpak is the primary target (GNOME runtime with `org.freedesktop.Platform.ffmpeg-full` extension, `--device=dri`, PipeWire socket, `--filesystem=xdg-videos` + portals for file pickers).
  * AppImage and `.rpm`/`.deb` via the Tauri bundler.
  * A `.desktop` file with MIME associations for the project format.
* **Runtime env handling (Linux WebKitGTK)**: detect NVIDIA proprietary + Wayland and, if WebKit rendering issues are detected (blank webview), set `WEBKIT_DISABLE_DMABUF_RENDERER=1` before webview creation (configurable in Settings → Performance → "Compatibility rendering").

---

## 23. Implementation phases and acceptance gates

Each phase ends with a **gate**: tests green, `cargo clippy`/`eslint` clean, `docs/PROGRESS.md` updated (what's done, what's deferred, measured perf numbers).

### Phase 0: Foundation and de-risking
1. Toolchain: install `rustup` (user-local), `pnpm` workspace, Vite+Solid app, Tauri 2 app shell, Cargo workspace with all crates stubbed, lint/format configs, CI workflow file, `rust-toolchain.toml`.
2. Spikes (each as a `cutline-cli bench …` subcommand + short ADR):
   * **Transport benchmark** (§13): ≥ 250 MB/s, p99 ≤ 8 ms per 3.1 MB frame. Pick a transport.
   * **wgpu**: enumerate adapters (Intel, NVIDIA), render offscreen, I420 compute conversion + readback timing at 1080p (target ≤ 4 ms GPU + ≤ 3 ms readback).
   * **FFmpeg HW decode**: VAAPI on Intel iGPU and CUDA on NVIDIA, 1080p/4K H.264/HEVC decode fps, seek latency.
3. **Gate**: the app window opens with the empty editor layout skeleton. The bench numbers are recorded and ADR-0007 decided.

### Phase 1: Model, commands, persistence
`cl-core`, `cl-model` (all P0 commands, undo/redo, transactions, invariants, property tests), `cl-project-io` (save/load/autosave/backups/recovery/migrations), specta bindings, UI mirror store with patch application.
**Gate**: property tests (10k cases) pass, and a project round-trips through disk.

### Phase 2: Media pipeline
Import, probe, keyframe index, decoder pool with HW accel + fallback, frame-accurate seek, caches, thumbnails/filmstrips, waveforms, proxies, job system with progress events.
**Gate**: frame-accuracy tests pass. Filmstrip and waveform generation for a 10-minute 1080p file completes in < 10 s (HW decode).

### Phase 3: Renderer and player
Compositor basics (YUV→linear, transform, crop, flip, opacity, blend modes, canvas background), preview producer + chosen transport, WebGL2 presenter, player UI with gizmo, Ratio, quality, fullscreen.
**Gate**: golden tests pass, and scrub latency budgets are met on the dev machine.

### Phase 4: Playback and audio
Audio engine (mixer, resampling, volume/fades, cpal output), master clock, scheduler, A/V sync, J/K/L, loop/range, audio scrubbing.
**Gate**: 60 s 1080p30 three-layer playback with 0 drops and A/V offset ≤ 15 ms (measured by the debug overlay + headless test).

### Phase 5: Editor UI, timeline and core editing
Full shell (top bar, menus, panels, splitters, layouts), media panel, Canvas timeline (all interactions in §16.5/§17.1), toolbar, track headers, markers, snapping, magnet, linkage, preview axis, context menu, inspector framework (PropertyRow, Video Basic, Audio Basic, Details), keymap system + shortcuts dialog, home screen.
**Gate**: the stress project (1000 clips) keeps timeline frame time ≤ 8 ms p95. All §18 shortcuts are wired.

### Phase 6: Text, stickers, captions
Text engine (§9.6) + Text inspector + presets/animations/templates/bubbles; stickers (static/animated, import); captions (track, editor, SRT/VTT/LRC).

### Phase 7: Effects, transitions, filters, color, masks, keyframes
Shader system + all built-in effects/transitions; LUT generation + filters; Adjustment tab (Basic/HSL/Curves/Wheels) + adjustment layers; masks; chroma key; clip animations; keyframes everywhere + graph editor; copy/paste attributes; Apply to all; Save as preset.

### Phase 8: Speed and advanced audio
Constant/curve speed with curve editor, reverse, freeze frame, frame blending; voice changer, loudness normalization, beat detection, voiceover recording, separate/extract audio.

### Phase 9: Export
Export dialog, encoder probing, HW/SW encode, audio-only, GIF, still frame, selected clips, captions export, progress/cancel, size estimate.
**Gate**: export tests validated by ffprobe; 1080p30 H.264 export ≥ 3× realtime with HW encode on simple timeline.

### Phase 10: Polish, performance and packaging
Settings dialog (all options), relink dialog, error handling/toasts, empty states, a11y pass, i18n extraction, perf profiling pass (fix any budget misses), Flatpak/AppImage manifests, README with build instructions, About/licenses.

---

## 24. Risks and mitigations

| Risk | Mitigation |
|---|---|
| WebKitGTK binary transfer too slow for fullscreen preview | Phase 0 benchmark; render preview at panel size; I420 (1.5 B/px); fallback native GTK overlay surface (ADR-0007) |
| WebKitGTK + NVIDIA/Wayland rendering glitches | DMABUF-renderer compatibility toggle; prefer Intel iGPU for WebView compositing; test both GPUs |
| Long-GOP seek latency | keyframe index, decoder reuse, forward-decode heuristics, rendered-frame cache, proxies |
| HW decode driver variance | capability probe per codec/profile at startup; per-media fallback to SW on first error |
| Effects library size | data-driven manifests + shared WGSL library; generate previews automatically |
| Model divergence TS vs Rust placement logic | shared JSON test vectors; Rust is authoritative on commit |
| Real-time audio glitches | lock-free ring, no alloc in callback, generous pre-roll, xrun counter in debug overlay |
| Licensing (x264/x265 GPL, FFmpeg) | dynamic link system/Flatpak FFmpeg; document in `docs/LICENSING.md`; project license decision deferred to owner |
| Scope size | strict phase gates; P2 items explicitly deferred |

---

## 25. Environment notes (developer machine, 2026-11-29)

* Fedora 45, Wayland session, x86_64. GPUs: Intel Alder Lake UHD (Vulkan 1.4, VAAPI via `libva-intel-media-driver`) + NVIDIA RTX 2050 (Vulkan 1.4, proprietary driver). Also llvmpipe.
* Installed: FFmpeg 9.0.2 runtime (RPM Fusion), WebKitGTK 4.1 runtime 2.54, gcc/g++/make/pkg-config, Node 22, pnpm.
* **Missing (requires `sudo`, the user must run it):**
  ```bash
  sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel javascriptcoregtk4.1-devel \
      openssl-devel librsvg2-devel libappindicator-gtk3-devel libxdo-devel \
      ffmpeg-devel clang-devel alsa-lib-devel pipewire-devel libva-utils
  ```
* **Rust is not installed.** Install user-locally: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile default`, then `source ~/.cargo/env`.
* Crate versions observed on crates.io today: `ffmpeg-next` 9.1.0 (FFmpeg 9 compatible), `wgpu` 30.0.2, `tauri` 2.13.0, `cosmic-text` 0.19, `cpal` 0.18.2, `rubato` 5.1.
