# Flickline Documentation

**Version 0.1.0** · **License:** GPL-3.0-or-later · **Platforms:** Linux (x86_64) & Windows (10 / 11, x64)

Flickline is a fast, offline, GPU-accelerated non-linear video editor for Linux and Windows. Combining a Rust media and rendering engine (`wgpu`, `cosmic-text`, `cpal`, FFmpeg) with a reactive SolidJS desktop interface inside Tauri 2, Flickline delivers responsive multi-track editing, real-time WGSL shaders, professional color grading, video stabilization, multi-camera editing, smart editing tools, keyframe animation, studio-grade audio processing, light and dark themes, and hardware-accelerated export — completely offline, with no accounts, no cloud dependencies, and no telemetry.

> Flickline is an independent open-source project and is not affiliated with CapCut or ByteDance.

---

## Table of Contents

1. [Design Principles](#1-design-principles)
2. [Installation & Platform Support](#2-installation--platform-support)
3. [Features & User Guide](#3-features--user-guide)
   - [Projects, Themes, Language & Safety](#31-projects-themes-language--safety)
   - [Timeline & Editing](#32-timeline--editing)
   - [Source Monitor & Media](#33-source-monitor--media)
   - [Stabilization & Multi-Camera](#34-stabilization--multi-camera)
   - [Effects, Transitions & Clip Animations](#35-effects-transitions--clip-animations)
   - [Colour](#36-colour)
   - [Text, Stickers, Shapes & Captions](#37-text-stickers-shapes--captions)
   - [Compositing](#38-compositing)
   - [Speed](#39-speed)
   - [Sound](#310-sound)
   - [Export & Interchange](#311-export--interchange)
   - [Help & Diagnostics](#312-help--diagnostics)
4. [System Architecture](#4-system-architecture)
   - [High-Level Data Flow](#41-high-level-data-flow)
   - [Workspace & Crate Map](#42-workspace--crate-map)
   - [Key Architectural Decisions](#43-key-architectural-decisions)
5. [Keyboard Shortcuts](#5-keyboard-shortcuts)
6. [Headless CLI (`flickline-cli`)](#6-headless-cli-flickline-cli)
7. [Storage Paths & Environment Variables](#7-storage-paths--environment-variables)
8. [Performance & Benchmarks](#8-performance--benchmarks)
9. [Building from Source & Testing](#9-building-from-source--testing)
10. [Contributing & Hardware Testing](#10-contributing--hardware-testing)
11. [Troubleshooting](#11-troubleshooting)
12. [Licensing & Third-Party Notices](#12-licensing--third-party-notices)

---

## 1. Design Principles

- **100% Offline & Privacy-First:** Every project, media file, cache, autosave, and export remains strictly on local storage. Flickline makes no network calls during editing or export; the only one it makes is the update check, which can be switched off in Settings.
- **Frame-Exact Timing:** All timeline positions, durations, and keyframes are stored as integer **flicks** ($1\text{ second} = 705{,}600{,}000\text{ flicks}$), cleanly dividing every standard video frame rate (23.976, 24, 25, 29.97, 30, 50, 59.94, 60, 120 fps) and audio sample rate (44.1 kHz, 48 kHz, 96 kHz) with zero floating-point drift.
- **Rust Owns the Heavy Lifting:** Decoding, frame caching, GPU compositing, audio mixing, persistence, and export execute entirely in native Rust threads; the SolidJS frontend acts as a thin, responsive view over an authoritative Rust model.
- **Predictable Performance:** Bounded caches, automatic hardware decoding for heavy sources, off-main-thread I/O, virtualized Canvas2D timeline rendering, lock-free real-time audio ring buffers, and explicit latency budgets keep scrubbing and playback fluid even on large timelines.
- **Self-Contained & License-Clean:** Built-in WGSL shaders, 3D LUT recipes, clip/text animations, 36 studio CC0 sound effects, and open-source fonts ship cleanly with the GPL-3.0-or-later application. On Linux, Flickline uses the system FFmpeg; Windows packages bundle an unmodified, separately executed GPL shared FFmpeg build (see [`docs/LICENSING.md`](LICENSING.md)).

---

## 2. Installation & Platform Support

Flickline provides prebuilt one-click downloads on the [GitHub Releases](https://github.com/sohaib572010-cmd/flickline/releases/latest) page for both Linux and Windows:

### Linux (x86_64)

Prebuilt on Ubuntu 22.04 LTS (`glibc 2.35`) for broad compatibility across modern x86_64 Linux distributions:

| Format | Target Distributions | Install / Run |
|---|---|---|
| **AppImage** (`Flickline-linux-x86_64.AppImage`) | **All Linux distros** (Ubuntu, Debian, Fedora, Arch, openSUSE, Mint, Pop!_OS, Manjaro, NixOS, Void, Gentoo, etc.) | Download, mark executable (`chmod +x Flickline-linux-x86_64.AppImage`), and launch — zero installation required |
| **Debian Package** (`Flickline-linux-amd64.deb`) | Debian 12+, Ubuntu 22.04+, Linux Mint, Pop!_OS, Zorin OS, elementary OS, MX Linux | `sudo apt install ./Flickline-linux-amd64.deb` |
| **RPM Package** (`Flickline-linux-x86_64.rpm`) | Fedora 38+, RHEL 9+, Rocky/AlmaLinux 9+, CentOS Stream, openSUSE Leap/Tumbleweed | `sudo dnf install ./Flickline-linux-x86_64.rpm` (or `sudo zypper install`) |
| **Portable Archive** (`Flickline-linux-x86_64.tar.gz`) | Arch Linux, EndeavourOS, CachyOS, Gentoo, Void, Slackware, custom setups | Extract and run `./flickline` or `./install.sh` to install desktop launcher & CLI into `~/.local` |
| **Flatpak Manifest** | Any distro with Flatpak | Build locally via `packaging/flatpak/org.flickline.Flickline.yml` |

### Windows (10 / 11, x64)

| Format | Details | Install / Run |
|---|---|---|
| **Windows Installer** (`Flickline-windows-x64-setup.exe`) | NSIS per-user installer (no administrator rights needed); installs WebView2 if missing | Download and run the installer |
| **Windows Portable** (`Flickline-windows-x64-portable.zip`) | Self-contained folder including `flickline.exe`, `flickline-cli.exe`, bundled fonts, and FFmpeg | Unzip anywhere and launch `flickline.exe` |

- **Bundled FFmpeg:** Windows packages include an unmodified GPL shared build of FFmpeg (`ffmpeg/ffmpeg.exe`, `ffmpeg/ffprobe.exe`, DLLs, and `ffmpeg/LICENSE.txt`) — nothing else to install.
- **Runtime:** Uses the Microsoft Edge WebView2 runtime pre-installed on Windows 10/11 and DirectX 12 / Vulkan via `wgpu`.

### Updates

Flickline looks for a new release at startup (switch it off in **Settings**) or with **Menu → Check for updates…**. **Update now** downloads it, checks its signature, saves the project, replaces the old version and opens the new one.

| Installed as | What happens |
|---|---|
| `.rpm`, `.deb` | The system package is replaced, without a password for the person at the computer |
| AppImage | The file is replaced where it is |
| Windows installer | The new installer runs by itself, without administrator rights |
| `.tar.gz`, portable `.zip`, Flatpak, Silverblue | The dialog offers the right download |

From v1.0.0 or earlier on Fedora, install the new `.rpm` once by hand: `sudo dnf install ./Flickline-linux-x86_64.rpm`. How it works: [ADR-0022](adr/0022-updates.md).

### Runtime Requirements

- **OS:** 64-bit Linux (x86_64, Wayland or X11) or 64-bit Windows 10 / 11 (x64).
- **Graphics:** Vulkan 1.1+, OpenGL 3.3+, or DirectX 12 (Windows) GPU driver (Mesa RADV/Iris/Zink, NVIDIA, AMD, Intel, or software fallback).
- **Media Tools:** On Linux, `ffmpeg` and `ffprobe` on `PATH` (declared as a package dependency in `.deb` and `.rpm`; AppImage strips its internal `APPDIR` library paths when spawning system `ffmpeg`/`ffprobe` so newer distros work cleanly). On Windows, FFmpeg is bundled automatically.
- **Audio:** PipeWire / ALSA on Linux, WASAPI on Windows (via `cpal`).
- **Desktop WebView:** GTK 3 + WebKitGTK 4.1 on Linux (pulled automatically by `.deb`/`.rpm` and bundled inside the AppImage); WebView2 on Windows.

---

## 3. Features & User Guide

### 3.1 Projects, Themes, Language & Safety

- **Project hub:** search, sorting, grid/list view, canvas presets (16:9, 9:16, 1:1, 4:3, 21:9, 4K), a trash for deleted projects, and a tutorial project. Drop media files on the hub to create a project.
- **Themes and size:** dark, light or following the system; interface size 80–150 %.
- **Language:** English and Arabic. Arabic mirrors the window; the timeline, player and timecodes keep running from left to right. By default the language follows the system (**Settings → General → Language**).
- **Command palette (`Ctrl+K`):** find any command, clip, media file, effect, filter, transition or sticker by name.
- **Autosave and backups:** projects are versioned JSON, written by temp-file rename. Backups rotate and can be opened from the menu. After a crash the newest intact state is opened.
- **Missing media:** the Relink dialog searches folders for moved files. Export refuses with a list of what is missing.
- **Packaging:** copy a project with its media, fonts, LUTs and stickers to a folder or a single archive.
- **Notes, history, workspaces:** notes per project, an edit history to step through, saved panel layouts, and the player in a window of its own for a second screen.

### 3.2 Timeline & Editing

- **Tools:** select (`A`), split (`B`), ripple (`R`), roll (`T`), slip (`Y`), slide (`U`) and hand (`H`). Every drag shows its result while dragging and is one undo step; `Esc` cancels it.
- **Linked sound:** picture and separated sound stay in sync through every timing edit. Hold `Alt` to edit one alone (J and L cuts). Clips out of sync show by how many frames.
- **Main-track magnet (`P`), snapping (`N`), linkage (`` ` ``)** and the time axis under the pointer (`S`).
- **Tracks:** reorder by dragging, rename, resize, lock, hide, mute, solo.
- **Range edits:** lift (`;`) and extract (`'`) the in/out range, delete left/right of the playhead (`Q` / `W`), close gaps, fit a clip to the range.
- **Compounds (`Alt+G`):** double-click one to edit inside it; the path above the timeline leads back.
- **Markers:** on the timeline and on clips, with name, colour, note and length; list and export as chapters.
- **Smart editing:** split at scene changes, remove silences, and cut to the beat, each in one undo step.
- **Attributes:** choose which attributes to paste (`Ctrl+Alt+V`) or remove (`Ctrl+Alt+X`).

### 3.3 Source Monitor & Media

- Double-click a file in the bin to open it in the source monitor. Mark in and out (`I` / `O`), then insert (`,`), overwrite (`.`) or append (`Shift+E`). The marked part is what gets added, also by dragging. Marked parts can be kept as subclips.
- Folders, labels, sorting and search in the bin; import of whole folders and numbered picture sequences.
- **Proxies:** made automatically for heavy files, always, or never (project settings). Export always uses the originals.

### 3.4 Stabilization & Multi-Camera

- **Stabilize** (*Video → Basic*): one motion analysis per file, then smooth or tripod mode with automatic edge cropping, live on the GPU.
- **Multicam:** sync angles by sound, timeline position or first frame, watch them in the angle viewer (`Alt+Shift+V`) and cut with `1`–`9`, also during playback.

### 3.5 Effects, Transitions & Clip Animations

- **51 effects** and **42 transitions** as WGSL shaders with JSON manifests (`ADR-0010`). Thumbnails are rendered with your own footage. Effects apply to video, stickers, compounds, and to everything below on an effect track.
- Transitions have a length, an easing and a position at the cut, and can cross-fade the sound. `Ctrl+Shift+D` adds the default one.
- **62 clip animations** (*In*, *Out*, *Combo*), **pan and zoom** with start and end frame, and motion blur per clip.

### 3.6 Colour

- Exposure to vignette, 8-band HSL, RGB and luma curves, lift/gamma/gain/offset wheels, 39 built-in filters, custom `.cube` LUTs.
- **Scopes:** waveform, RGB parade, vectorscope and histogram beside the player.
- **Grading:** compare before and after with a wipe (`Alt+C`), copy and paste a grade, keep versions, switch or reset each section, and adjustment layers.

### 3.7 Text, Stickers, Shapes & Captions

- **Write on the canvas:** double-click text and type. Caret, selection and line breaks come from the renderer, so the picture does not change when you finish. Works on turned text, with right-to-left scripts and input methods.
- **Style any part of a text:** font, size, colour, bold and more per selection. Wrap width, line and letter spacing, alignment, curve, stroke, glow, shadow, background, 12 bubbles, 44 styles, 40 animations, 12 templates.
- **Fonts:** 14 bundled families, system fonts, and import of `.ttf`, `.otf`, `.ttc`, with filters per script.
- **Stickers:** 297 built in, or your own PNG, SVG, GIF, WebP. Drag them where they should go; guides and snapping help align them. Move, scale, turn, group, and keyframe a path.
- **Shapes and generators:** rectangle, ellipse, triangle, polygon, star, heart, line, arrow and full backgrounds, with solid or gradient fill.
- **Captions:** a list editor with search and replace, splitting and merging, shared style, and SRT / VTT / LRC import and export.

### 3.8 Compositing

- 17 blend modes, a list of masks per clip (split, mirror, circle, rectangle, heart, star, drawn path) that add, subtract or intersect, track mattes, chroma key with eyedropper, corner pin, crop with straightening, and a canvas background per clip.
- **Keyframes** for position, scale, rotation, opacity, crop, colour, volume and effects, with an easing editor, a keyframe panel (`Alt+K`) and motion paths on the canvas.

### 3.9 Speed

- Constant speed with or without pitch, speed curves that may be split, reverse, freeze frames.
- Slow motion by repeating, blending, or **smooth** in-between pictures computed once per clip.
- **Rendered ranges:** render a heavy part of the timeline in advance for playing.

### 3.10 Sound

- **Mixer:** faders, pan, meters, mute and solo per track, and a master bus.
- **Effects:** equaliser, compressor, limiter, gate, de-esser, reverb, delay, pitch, noise reduction, 10 voice presets. **Ducking** lowers music under speech.
- Volume lines with keyframes on the clip, fades with shapes, cross-fades at cuts, choice of the sound track inside a file, stereo waveforms.
- **Voice-over:** records while the timeline plays, places the take exactly, and keeps several takes.
- Loudness measuring and normalising (EBU R128), beat detection, 36 CC0 sound effects.

### 3.11 Export & Interchange

- **Video:** H.264, HEVC, AV1, VP9, ProRes (also with transparency) in MP4, MOV, WebM and MKV. **Others:** GIF and moving WebP, picture sequences, sound only, a single frame as PNG/JPEG.
- **Hardware encoding:** NVENC, Quick Sync, AMF, VAAPI and Media Foundation. Each is tried on this computer first; if one fails, software takes over.
- Quality by level, bit rate or target file size; presets for common platforms, and your own.
- **Export queue:** exports run in the background while you go on editing, one after another, and survive a restart. A finished file replaces an old one only at the end, so cancelling never harms it.
- **Interchange:** save and open OpenTimelineIO, save FCPXML and EDL. What a format cannot hold is listed.

### 3.12 Help & Diagnostics

- **Help → Diagnostics** shows versions, graphics card, encoders and the log, and copies them without file paths.
- **Safe mode** starts after two crashes in a row: software rendering and default settings, your own settings stay untouched.

---

## 4. System Architecture

### 4.1 High-Level Data Flow

```text
┌───────────────────────────────────────────────────────────────────────────┐
│                         Desktop UI (SolidJS + TS)                         │
│  ┌──────────────┐  ┌───────────────────────┐  ┌────────────────────────┐  │
│  │ Inspector &  │  │ Canvas2D Virtualized  │  │ WebGL2 I420 Presenter  │  │
│  │ Asset Panels │  │ 3-Layer Timeline      │  │ + Transform Gizmos     │  │
│  └──────┬───────┘  └───────────┬───────────┘  └───────────▲────────────┘  │
│         │ Typed IPC (Specta)   │                          │ cl-frame://   │
└─────────┼──────────────────────┼──────────────────────────┼───────────────┘
          ▼                      ▼                          │ (binary I420)
┌───────────────────────────────────────────────────────────┴───────────────┐
│                      Tauri 2 Shell (src-tauri/)                           │
│  66 IPC Commands · Event Forwarder · cl-frame:// & cl-media:// Protocols  │
└────────────────────────────────────┬──────────────────────────────────────┘
                                     ▼
┌───────────────────────────────────────────────────────────────────────────┐
│                     Headless Application Core (cl-app)                    │
│  ┌─────────────┐   ┌─────────────┐   ┌─────────────┐   ┌───────────────┐  │
│  │  cl-model   │◄─►│  cl-engine  │◄─►│  cl-render  │   │  cl-export    │  │
│  │ Authorita-  │   │ Playback &  │   │ wgpu 30     │   │ Async Readback│  │
│  │ tive State  │   │ A/V Sync    │   │ Rgba16Float │   │ NVENC/VAAPI/SW│  │
│  │ Diff Undo   │   └──────┬──────┘   │ + WGSL FX   │   └───────────────┘  │
│  └──────┬──────┘          │          └──────▲──────┘                      │
│         │          ┌──────┴──────┐          │                             │
│         ▼          ▼             ▼          │                             │
│  ┌─────────────┐ ┌───────────┐ ┌────────────┴──┐   ┌───────────────────┐  │
│  │cl-project-io│ │ cl-audio  │ │   cl-media    │   │     cl-assets     │  │
│  │ Atomic Save │ │ Mixer/DSP │ │ Decode Pool   │   │ Embedded Shaders, │  │
│  │ Backups/SRT │ │ cpal/rtrb │ │ Proxies/Cache │   │ LUTs, SFX, Presets│  │
│  └─────────────┘ └───────────┘ └───────────────┘   └───────────────────┘  │
└───────────────────────────────────────────────────────────────────────────┘
```

### 4.2 Workspace & Crate Map

| Path | Responsibility |
|---|---|
| `crates/cl-core` | Exact flick-based time (`Flicks`), strongly-typed IDs, rational frame rates, 2D geometry, color math |
| `crates/cl-model` | Authoritative project schema, editing commands, multicam groups, diff-based undo/redo, transactions, invariants, frame evaluator (also compiles to WebAssembly) |
| `crates/cl-media` | Media probing, CLI/native FFmpeg decoding (with HW decode for heavy sources & AppImage system-env isolation), camera-motion stabilization analysis, scene/silence detection, LRU decoder pool with read-ahead & prefetch, CPU frame cache, filmstrips, waveforms, `.cljpg` proxies |
| `crates/cl-render` | `wgpu` 30 GPU compositor (`Rgba16Float`), WGSL shader runtime, stabilization pre-transform, 3D LUTs, SDF masks, chroma key, motion blur, `cosmic-text` text engine (with COLRv1 color emoji & bundled font precedence), I420 compute conversion |
| `crates/cl-audio` | Multi-track mixer, DSP chain, STFT spectral-gating noise reduction, WSOLA time-stretch, 10 voice FX, EBU R128 loudness, FFT beat detection, audio-onset multicam sync, `cpal` playback & voiceover recording |
| `crates/cl-engine` | Playback scheduler, audio master clock synchronization, seek coalescing, scrub frame handling, preview transport ring |
| `crates/cl-export` | Hardware/software encoder selection, async GPU readback, bounded multi-threaded muxing/encoding pipeline |
| `crates/cl-assets` | Compile-time embedded WGSL effects (51), transitions (42), procedural 33³ LUTs (39), CC0 WAV SFX (36), stickers (297), text presets |
| `crates/cl-project-io` | Atomic persistence, autosave, rotating backups, crash recovery, schema migrations, cross-platform paths (Linux XDG / Windows Known Folders), media relinking, SRT/VTT/LRC captions |
| `crates/cl-app` | Headless application controller orchestrating all subsystems, GPU-rendered effect/transition/filter thumbnailer (`fxthumb`), smart editing tools; wrapped by the Tauri shell and testable without a GUI |
| `crates/cl-cli` | `flickline-cli` scriptable headless CLI for media probing, project creation, frame rendering, proxy generation, export, and benchmarking |
| `crates/cl-update` | Release manifest, package signatures, and the root helper that installs `.rpm` and `.deb` updates |
| `crates/cl-wasm` | WebAssembly compilation target of `cl-model` powering browser mock-mode UI development |
| `crates/cl-bindings` | Automatic Specta TypeScript type generator (`ui/src/core/ipc/bindings.ts`) |
| `src-tauri/` | Isolated Tauri 2 shell (`ADR-0014`), native file dialogs, `cl-frame://` and `cl-media://` custom URI protocols (WebKitGTK & WebView2), NSIS Windows packaging config, NVIDIA/Wayland WebKitGTK safeguards |
| `ui/` | SolidJS + TypeScript reactive desktop frontend with tokenized dark/light themes, strict typing, unit tests, and mock WASM mode |
| `assets/` | Source assets: WGSL effects & transitions, LUT manifests, animation JSONs, CC0 WAV SFX, and 14 open-source font families (including Noto Color Emoji COLRv1) |
| `packaging/` | Linux `.desktop` file, AppStream metainfo XML, application icons, install scripts, and Flatpak manifest |

### 4.3 Key Architectural Decisions

All major architectural decisions are recorded as Architecture Decision Records in [`docs/adr/`](adr/):

- **Tauri 2 Desktop Shell (`ADR-0001`, `ADR-0014`, `ADR-0015`):** Keeps the desktop shell isolated from the pure-Rust engine workspace so the engine builds and tests without GTK/WebKit or WebView2 headers.
- **Custom Binary Preview Transport (`ADR-0007`):** Rendered frames are converted on the GPU to I420 (1.5 bytes/pixel vs. 4 bytes/pixel RGBA) and streamed via `cl-frame://localhost/next?after=<seq>` (or `http://cl-frame.localhost/...` on Windows WebView2) directly into a WebGL2 YUV presenter, avoiding Base64/JSON serialization overhead and achieving 440 MB/s (142 fps at 1080p) inside WebKitGTK.
- **Authoritative Model & Diff-Based Undo (`ADR-0005`, `ADR-0013`):** The Rust model validates every edit and returns compact forward/inverse patches; the UI mirrors state reactively without duplicating domain logic.
- **FFmpeg Subprocess & Optional Native Backend (`ADR-0004`):** Uses external `ffmpeg`/`ffprobe` binaries over pipes (system FFmpeg on Linux; bundled shared FFmpeg next to `flickline.exe` on Windows), with an optional `--features native` flag for in-process `libav*` linking.
- **Live Edits (`ADR-0018`):** Gestures and typing are drawn from an overlay in the same frame and committed as one command on release.
- **Text Pipeline (`ADR-0019`):** The renderer owns text layout; the canvas editor draws caret and selection from it.
- **Linked Editing (`ADR-0020`) and Schema 2 (`ADR-0021`):** Linked clips are kept in sync by the model; projects have a new schema number.
- **Updates (`ADR-0022`):** Signed packages, a small polkit helper for `.rpm` and `.deb`, and a restart by the app itself.
- **Typed IPC Contract (`ADR-0012`, `ADR-0017`):** Specta generates TypeScript definitions from Rust structs; CI enforces zero drift via `cargo run -q -p cl-bindings -- --check`.

---

## 5. Keyboard Shortcuts

Flickline ships with a customizable keymap supporting **Flickline Default**, **Premiere-like**, and **Final Cut-like** presets (configurable in **Shortcuts**, `Ctrl+/`).

### General & Editing

| Action | Shortcut |
|---|---|
| New project | `Ctrl+N` |
| Import media | `Ctrl+I` |
| Save | `Ctrl+S` |
| Export | `Ctrl+E` |
| Undo | `Ctrl+Z` |
| Redo | `Ctrl+Shift+Z` or `Ctrl+Y` |
| Cut | `Ctrl+X` |
| Copy | `Ctrl+C` |
| Paste | `Ctrl+V` |
| Duplicate | `Ctrl+D` |
| Select all | `Ctrl+A` |
| Deselect | `Esc` or `Alt+X` |
| Copy attributes | `Ctrl+Shift+C` |
| Paste attributes | `Ctrl+Shift+V` |
| Paste attributes… | `Ctrl+Alt+V` |
| Remove attributes… | `Ctrl+Alt+X` |
| Command palette | `Ctrl+K` or `Ctrl+Shift+P` |
| Settings | `Ctrl+,` |
| Shortcuts | `Ctrl+/` |
| Back to home | `Ctrl+Alt+Q` |
| Quit | `Ctrl+Q` |

### Playback & Player

| Action | Shortcut |
|---|---|
| Play / Pause | `Space` |
| Play range | `Shift+Space` |
| Shuttle reverse | `J` |
| Shuttle stop | `K` |
| Shuttle forward | `L` |
| Previous frame | `Left` |
| Next frame | `Right` |
| Back 5 frames | `Shift+Left` |
| Forward 5 frames | `Shift+Right` |
| Previous edit point | `Up` |
| Next edit point | `Down` |
| Go to start | `Home` |
| Go to end | `End` |
| Set in point | `I` |
| Set out point | `O` |
| Fullscreen preview | `Ctrl+Shift+F` |
| Fit preview to window | `Alt+Shift+Z` |

### Tools

| Action | Shortcut |
|---|---|
| Select tool | `A` |
| Split tool | `B` |
| Ripple tool | `R` |
| Roll tool | `T` |
| Slip tool | `Y` |
| Slide tool | `U` |
| Hand tool | `H` |

### Clips, Text & Colour

| Action | Shortcut |
|---|---|
| Split | `Ctrl+B` |
| Split all tracks | `Ctrl+Shift+B` |
| Delete left | `Q` |
| Delete right | `W` |
| Delete | `Delete` or `Backspace` |
| Ripple delete | `Shift+Delete` |
| Rename clip / edit text | `F2` |
| Lift range (leave a gap) | `;` |
| Extract range (close the gap) | `'` |
| Deactivate clip | `V` |
| Group | `Ctrl+G` |
| Ungroup | `Ctrl+Shift+G` |
| Create compound clip | `Alt+G` |
| Undo compound clip | `Alt+Shift+G` |
| Separate audio | `Ctrl+Shift+S` |
| Add default transition | `Ctrl+Shift+D` |
| Compare before and after color | `Alt+C` |
| Speed panel | `Ctrl+R` |
| Curve speed | `Shift+B` |
| Volume +1 dB | `Ctrl+Alt+.` |
| Volume −1 dB | `Ctrl+Alt+,` |
| Next clip on the track | `Ctrl+Right` |
| Previous clip on the track | `Ctrl+Left` |
| Clip on the track above | `Ctrl+Up` |
| Clip on the track below | `Ctrl+Down` |
| Nudge left 1 frame | `Alt+Left` |
| Nudge right 1 frame | `Alt+Right` |
| Move clip to track above | `Alt+Up` |
| Move clip to track below | `Alt+Down` |
| Select clips left of playhead | `[` |
| Select clips right of playhead | `]` |
| Select clip under playhead | `Shift+X` |
| Add text | `Ctrl+T` |
| Edit text on canvas | `Enter` |
| Add caption | `Ctrl+Shift+T` |
| Bring forward | `Ctrl+]` |
| Send backward | `Ctrl+[` |

### Source Monitor & Media Bin

| Action | Shortcut |
|---|---|
| Remove selected media | `Delete` or `Backspace` |
| Select all media | `Ctrl+A` |
| Add selected media to timeline | `Enter` |
| Insert source at the playhead | `,` |
| Overwrite with source | `.` |
| Append source to the timeline | `Shift+E` |

### Timeline, Markers, Multicam & Keyframes

| Action | Shortcut |
|---|---|
| Leave compound clip | `Alt+Home` |
| Main track magnet | `P` |
| Auto snapping | `N` |
| Linkage | `` ` `` |
| Preview axis | `S` |
| Zoom in | `Ctrl+=` |
| Zoom out | `Ctrl+-` |
| Fit timeline | `Shift+Z` |
| Zoom to selection | `Shift+F` |
| Add marker | `M` |
| Add marker and edit | `Alt+M` |
| Add clip marker | `Ctrl+M` |
| Next marker | `Shift+M` |
| Previous marker | `Alt+Shift+M` |
| Angle viewer | `Alt+Shift+V` |
| Switch to angle 1–9 | `1` – `9` |
| Keyframe graph panel | `Alt+K` |
| Add keyframe (transform) | `Shift+=` |
| Previous keyframe | `Alt+J` |
| Next keyframe | `Alt+L` |
| Delete selected keyframe | `Delete` or `Backspace` |
| Move keyframes 1 frame left | `Alt+,` |
| Move keyframes 1 frame right | `Alt+.` |
| Performance overlay | `Ctrl+Alt+Shift+D` |

The **Shortcuts** dialog lists every command, also those without a key, and lets you change them.

---

## 6. Headless CLI (`flickline-cli`)

Flickline includes a scriptable command-line interface (`flickline-cli`) for automated rendering, batch exports, proxy generation, media inspection, and performance benchmarking:

```bash
# Inspect media metadata as JSON
flickline-cli probe clip.mp4

# Assemble a project programmatically with transitions, filters, and titles
flickline-cli new-project \
  --media clip1.mp4 clip2.mp4 \
  --title "Opening Title" \
  --transition tr.mix \
  --filter lut.tealorange \
  --out demo.json

# Render a single frame on the GPU to PNG or JPEG
flickline-cli render-frame demo.json --time 00:00:02:00 --out frame.png

# Generate low-latency indexed MJPEG (.cljpg) editing proxies
flickline-cli proxy demo.json

# Export a project using a built-in preset (1080p-h264, 720p-hevc, 4k-av1, 1080p-prores, 1080p-vp9)
flickline-cli export demo.json --preset 1080p-h264 --out output.mp4

# List detected GPU adapters and built-in shaders/LUTs
flickline-cli adapters
flickline-cli assets

# Run engine benchmarks (render, scrub, model, playback, decode)
flickline-cli bench --help
```

---

## 7. Storage Paths & Environment Variables

### Storage Locations

Linux follows the XDG Base Directory Specification; Windows uses standard per-user Known Folders:

| Purpose | Linux Default Path | Windows Default Path |
|---|---|---|
| Configuration (`settings.json`, `keymap.json`) | `$XDG_CONFIG_HOME/flickline` (`~/.config/flickline`) | `%APPDATA%\Flickline\config` |
| Derived caches (thumbnails, waveforms, `.cljpg` proxies, motion analysis) | `$XDG_CACHE_HOME/flickline` (`~/.cache/flickline`) | `%LOCALAPPDATA%\Flickline\cache` |
| User assets (imported `.cube` LUTs, stickers, fonts) | `$XDG_DATA_HOME/flickline` (`~/.local/share/flickline`) | `%APPDATA%\Flickline\data` |
| State & logs | `$XDG_STATE_HOME/flickline` (`~/.local/state/flickline`) | `%LOCALAPPDATA%\Flickline\logs` |
| Projects & default exports | `~/Videos/Flickline/Projects` & `~/Videos/Flickline/Exports` | `%USERPROFILE%\Videos\Flickline\Projects` & `Exports` |

*(Projects root and export folders are configurable in Settings and the Export dialog.)*

### Environment Variables

| Variable | Description |
|---|---|
| `FLICKLINE_ADAPTER` | Override `wgpu` GPU adapter selection (e.g. `vulkan`, `dx12`, `gl`, `high`, `low`, or adapter substring) |
| `FLICKLINE_FFMPEG` / `FLICKLINE_FFPROBE` | Custom paths to `ffmpeg` and `ffprobe` executables (by default on Windows, Flickline checks `<exe dir>\ffmpeg\ffmpeg.exe` before `PATH`) |
| `FLICKLINE_ASSETS` | Override directory searched for bundled runtime assets (e.g. `fonts/`) |
| `WEBKIT_DISABLE_DMABUF_RENDERER` | Linux only: set to `1` to force WebKitGTK compatibility rendering or `0` to force normal rendering (compatibility rendering is chosen automatically when an NVIDIA card drives a Wayland display) |
| `RUST_LOG` | Configure tracing log verbosity (default: `info,wgpu_core=warn,wgpu_hal=warn,naga=warn`) |

---

## 8. Performance & Benchmarks

Measured on Linux with an NVIDIA GeForce RTX 2050 (Vulkan) and WebKitGTK 2.54.3 (full machine-readable reports in [`docs/bench/`](bench/)):

| Benchmark | Measured Result |
|---|---|
| **GPU Compositor + I420 Readback** (1080p, 3 video layers + text) | **2.76 ms mean** (1.25 ms render + 1.51 ms readback; p95 3.30 ms) |
| **Preview Transport** (1080p I420 via `cl-frame://` into WebGL2) | **440 MB/s (142 fps)**; WebGL2 texture upload p50 1 ms |
| **Virtualized Timeline** (1,000 clips, 20 tracks, 1600×900, 600 frames) | **2.0 ms p50 / 4.0 ms p95** (2.51 ms mean) |
| **Model Open & Edit Apply** (1,000 clips, 20 tracks) | **110.2 ms open**, **2.44 ms mean apply** (p95 2.97 ms), **0.010 ms frame eval** |
| **1080p30 H.264 Playback** (10 s real media) | **0 dropped frames** (311/300 rendered) |
| **4K60 10-bit HEVC Hardware Decode** (automatic HW decode for heavy sources) | **2.6 ms / frame** (down from 10.1 ms software decode) |
| **1080p H.264 Scrubbing** (drag steps) | **7.50 ms p50 / 12.33 ms p95** |
| **1080p30 H.264 Export** (`h264_nvenc`, 450 frames) | **4.95 s (90.9 fps, 3.03× realtime)** |
| **Media Derivation** (60 s 1080p filmstrip + waveform) | **0.95 s filmstrip + 0.48 s waveform** |

---

## 9. Building from Source & Testing

> **Note:** End users do **not** need Rust, Node.js, or `-dev`/`-devel` libraries — simply download a prebuilt package from [Section 2](#2-installation--platform-support).

### Prerequisites

Install Rust via [rustup](https://rustup.rs) (toolchain pinned in `rust-toolchain.toml`), Node.js 22+, `pnpm` 10, `ffmpeg`, and platform development libraries:

- **Debian / Ubuntu:**
  ```bash
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
    libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    libxdo-dev libdbus-1-dev libasound2-dev ffmpeg pkg-config
  ```
- **Fedora:**
  ```bash
  sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel javascriptcoregtk4.1-devel \
    openssl-devel librsvg2-devel libappindicator-gtk3-devel libxdo-devel dbus-devel \
    alsa-lib-devel pipewire-devel ffmpeg
  ```
- **Arch Linux:**
  ```bash
  sudo pacman -S --needed webkit2gtk-4.1 gtk3 libsoup3 librsvg libappindicator-gtk3 \
    xdotool dbus alsa-lib ffmpeg pkgconf
  ```
- **Windows (10 / 11, x64):**
  Install Visual Studio Build Tools ("Desktop development with C++"), Rust (`x86_64-pc-windows-msvc`), Node.js 22+, `pnpm` 10, and `ffmpeg` on `PATH` (or in `target\ffmpeg-win\` as configured in `.github/workflows/release.yml` for NSIS packaging). WebView2 is pre-installed on Windows 10/11.

### Build & Run

```bash
# 1. Install frontend dependencies and build the SolidJS bundle
pnpm install
pnpm build

# 2. Build and run the Tauri 2 desktop application
cd src-tauri
cargo run --release
```

**Optional `src-tauri` Cargo feature flags:**
- `output` *(enabled by default)* — Real-time audio playback and recording via `cpal`.
- `native` — In-process FFmpeg decoding with VAAPI/CUDA support (requires `ffmpeg-devel` and `clang-devel`).
- *Developer shim (`ADR-0016`):* On Linux machines with runtime GTK/WebKit libraries installed but without `-devel` headers, run `eval "$(scripts/dev-shim.sh)"` before `cargo build`/`cargo run` inside `src-tauri/`.

### Browser UI Development Mode (WASM)

Iterate on the UI directly in any browser backed by the real Rust editing model compiled to WebAssembly:

```bash
pnpm wasm       # Rebuild ui/src/core/wasm from crates/cl-model
pnpm dev:mock   # Starts Vite dev server at http://localhost:1420
```

### Verification & Quality Suite

```bash
# Rust formatting, strict clippy, bindings parity, and tests (including proptest & GPU goldens)
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo run -q -p cl-bindings -- --check
cargo nextest run --workspace           # or: cargo test --workspace

# Frontend typecheck, lint, unit tests, and production bundle
pnpm typecheck && pnpm lint && pnpm test && pnpm build

# Tauri desktop shell lint and tests
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test

# End-to-end UI regression tests (offscreen WebKitGTK)
scripts/e2e/run.sh
scripts/verify-export.py                # exports a 60 s showcase project in every format and measures the files
```

---

## 10. Contributing & Hardware Testing

Flickline is community-driven and welcomes Issues and Pull Requests from everyone:

- **Linux & Windows Testing:** Help validate the Linux AppImage, `.deb`, `.rpm`, and portable `.tar.gz`, as well as the Windows installer/portable zip across Debian, Ubuntu, Fedora, Arch, openSUSE, NixOS, Void, Gentoo, Linux Mint, Pop!_OS, derivative distros, and Windows 10/11.
- **GPU & Driver Coverage (NVIDIA, AMD, Intel):** Open an Issue or PR sharing test results for Vulkan/DX12/OpenGL compositing, timeline scrubbing, and hardware export (NVENC/VAAPI) on **NVIDIA**, **AMD**, and **Intel** GPUs across Linux (Wayland / X11) and Windows. Please include your OS/distro, GPU model, driver version, display server (if Linux), and the output of `flickline-cli adapters`.
- **Code, Shaders & Packaging:** Pull Requests for bug fixes, WGSL effects/transitions, UI enhancements, and distribution packaging (AUR, Flatpak, Nix, Winget/Scoop) are always welcome.

---

## 11. Troubleshooting

- **Blank or flickering window on NVIDIA + Wayland (Linux):** Flickline automatically sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` on Wayland when a display is connected to an NVIDIA card. It makes every repaint slower, so laptops whose screen is driven by the integrated GPU keep normal rendering. You can also toggle *Compatibility rendering* under **Settings → Performance** or export `WEBKIT_DISABLE_DMABUF_RENDERER=1` manually.
- **Wrong GPU selected on dual-GPU laptops:** Run `flickline-cli adapters` to list available Vulkan/DX12/GL devices and set `FLICKLINE_ADAPTER=<name>` (or `high` for discrete GPU).
- **Hardware export unavailable:** Verify `ffmpeg -encoders | grep -E "nvenc|qsv|amf|vaapi|_mf"` (or `ffmpeg.exe -encoders` on Windows) lists a working hardware encoder. Flickline automatically falls back to software encoders (`libx264`, `libx265`, `libsvtav1`, `libvpx-vp9`, `prores_ks`) if hardware acceleration is unavailable.
- **Long-GOP 4K scrubbing feels slow:** Set proxies to *Always* in the project settings, or make them for single files from their right-click menu.
- **The app closes or hangs at the start:** after two crashes in a row Flickline starts in safe mode. **Help → Diagnostics** shows the log and copies a report without file paths.
- **An older version cannot open my project:** projects saved by this version have schema 2. The file as it was before the first save is kept beside it as `project.v1.json`.
- **Audio device not listed or no sound:** Open **Settings → Audio** to select your active PipeWire/ALSA (Linux) or WASAPI (Windows) output and input devices without restarting Flickline.

---

## 12. Licensing & Third-Party Notices

Flickline is released under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** ([`LICENSE`](../LICENSE)). On Linux, Flickline invokes the system (or Flatpak runtime) FFmpeg. Windows packages include an unmodified, separately executed GPL shared build of FFmpeg from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (`ffmpeg/LICENSE.txt`, source at [ffmpeg.org](https://ffmpeg.org/download.html)). For full third-party dependency licenses and asset attributions (including CC0 sound effects and SIL OFL fonts), see [`docs/LICENSING.md`](LICENSING.md).
