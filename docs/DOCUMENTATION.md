# Flickline Documentation

**Version 0.1.0** · **License:** GPL-3.0-or-later · **Platforms:** Linux (x86_64) & Windows (10 / 11, x64)

Flickline is a fast, offline, GPU-accelerated non-linear video editor for Linux and Windows. Combining a Rust media and rendering engine (`wgpu`, `cosmic-text`, `cpal`, FFmpeg) with a reactive SolidJS desktop interface inside Tauri 2, Flickline delivers responsive multi-track editing, real-time WGSL shaders, professional color grading, video stabilization, multi-camera editing, smart editing tools, keyframe animation, studio-grade audio processing, light and dark themes, and hardware-accelerated export — completely offline, with no accounts, no cloud dependencies, and no telemetry.

> Flickline is an independent open-source project and is not affiliated with CapCut or ByteDance.

---

## Table of Contents

1. [Design Principles](#1-design-principles)
2. [Installation & Platform Support](#2-installation--platform-support)
3. [Features & User Guide](#3-features--user-guide)
   - [Project Hub, Themes, Autosave & Crash Recovery](#31-project-hub-themes-autosave--crash-recovery)
   - [Multi-Track Timeline & Smart Editing](#32-multi-track-timeline--smart-editing)
   - [Video Stabilization & Multi-Camera Editing](#33-video-stabilization--multi-camera-editing)
   - [GPU Effects & Transitions](#34-gpu-effects--transitions)
   - [Color Grading & 3D LUT Filters](#35-color-grading--3d-lut-filters)
   - [Typography, Multilingual Text, Stickers & Captions](#36-typography-multilingual-text-stickers--captions)
   - [Masks, Chroma Key & Compositing](#37-masks-chroma-key--compositing)
   - [Keyframes, Motion Paths, Motion Blur & Animations](#38-keyframes-motion-paths-motion-blur--animations)
   - [Speed Controls & Time Manipulation](#39-speed-controls--time-manipulation)
   - [Real-Time Audio Engine, Noise Reduction, Voiceover & Sound Effects](#310-real-time-audio-engine-noise-reduction-voiceover--sound-effects)
   - [Export & Hardware Acceleration](#311-export--hardware-acceleration)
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

- **100% Offline & Privacy-First:** Every project, media file, cache, autosave, and export remains strictly on local storage. Flickline makes zero network calls during editing or export.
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
| **Flatpak Manifest** | Any distro with Flatpak | Build locally via `packaging/flatpak/app.flickline.Flickline.yml` |

### Windows (10 / 11, x64)

| Format | Details | Install / Run |
|---|---|---|
| **Windows Installer** (`Flickline-windows-x64-setup.exe`) | NSIS per-user installer (no administrator rights needed); installs WebView2 if missing | Download and run the installer |
| **Windows Portable** (`Flickline-windows-x64-portable.zip`) | Self-contained folder including `flickline.exe`, `flickline-cli.exe`, bundled fonts, and FFmpeg | Unzip anywhere and launch `flickline.exe` |

- **Bundled FFmpeg:** Windows packages include an unmodified GPL shared build of FFmpeg (`ffmpeg/ffmpeg.exe`, `ffmpeg/ffprobe.exe`, DLLs, and `ffmpeg/LICENSE.txt`) — nothing else to install.
- **Runtime:** Uses the Microsoft Edge WebView2 runtime pre-installed on Windows 10/11 and DirectX 12 / Vulkan via `wgpu`.

### Runtime Requirements

- **OS:** 64-bit Linux (x86_64, Wayland or X11) or 64-bit Windows 10 / 11 (x64).
- **Graphics:** Vulkan 1.1+, OpenGL 3.3+, or DirectX 12 (Windows) GPU driver (Mesa RADV/Iris/Zink, NVIDIA, AMD, Intel, or software fallback).
- **Media Tools:** On Linux, `ffmpeg` and `ffprobe` on `PATH` (declared as a package dependency in `.deb` and `.rpm`; AppImage strips its internal `APPDIR` library paths when spawning system `ffmpeg`/`ffprobe` so newer distros work cleanly). On Windows, FFmpeg is bundled automatically.
- **Audio:** PipeWire / ALSA on Linux, WASAPI on Windows (via `cpal`).
- **Desktop WebView:** GTK 3 + WebKitGTK 4.1 on Linux (pulled automatically by `.deb`/`.rpm` and bundled inside the AppImage); WebView2 on Windows.

---

## 3. Features & User Guide

### 3.1 Project Hub, Themes, Autosave & Crash Recovery

- **Clean Project Hub:** Single streamlined toolbar with search, sorting, grid/list view toggle, quick media import, and **New project** with aspect/canvas presets (16:9, 9:16, 1:1, 4:3, custom). Drag and drop media files directly onto the hub to create a project immediately.
- **Light & Dark Themes:** Full tokenized **Dark**, **Light**, and **Match system** themes — switchable from the top bar toggle or **Settings → General**, with the virtualized timeline canvas, controls, and dialogs all adapting seamlessly.
- **Atomic Persistence:** Projects are stored as versioned JSON with schema migration support, written atomically via temp-file rename so interrupted writes never corrupt project files.
- **Autosave & Rotating Backups:** Periodic background autosaves and rotating snapshots protect work in progress; unclean shutdowns offer one-click crash recovery on reopen.
- **Missing Media Relinking:** If source files move or are renamed, the Relink dialog automatically searches candidate directories and restores references cleanly.
- **Cover Picker:** Capture any timeline frame or select a custom image as the project cover thumbnail.

### 3.2 Multi-Track Timeline & Smart Editing

- **Virtualized Canvas2D Renderer:** 3-layer composited timeline canvas (`background`, `content`, `overlay`) with vertical track culling, transition culling, ruler glyph atlas caching, and clip label sprite caching — maintaining smooth 60+ fps interaction even at 1,000 clips across 20 tracks.
- **Main-Track Magnet & A/V Linkage:** Toggleable magnetic primary storyline (`P`), snapping (`N`), linked audio/video clip movement (`` ` ``), and playhead axis locking (`S`).
- **Precision Trimming & Clip Tools:** Split (`Ctrl+B`), split across all tracks (`Ctrl+Shift+B`), delete left/right of playhead (`Q` / `W`), ripple delete (`Shift+Delete`), ripple/roll/slip trims, clip enable/disable (`V`), grouping (`Ctrl+G`), and nested compound clips (`Alt+G` / `Alt+Shift+G`).
- **Smart Editing Tools:**
  - **Split at Scene Changes:** Analyzes visual cut points on a downscaled video stream and splits the clip at every detected scene boundary in a single undoable transaction.
  - **Remove Silences:** Detects quiet spans via audio silence analysis and ripple-deletes dead air with configurable padding in one undo step — ideal for fast jump-cut editing of talking-head videos and podcasts.
- **Visual Media Aids:** Filmstrip video thumbnails, real-time audio waveforms, playhead scrub grains, timeline markers (`M`), and source media preview before inserting onto the timeline.
- **Copy/Paste Attributes & Presets:** Copy visual, color, audio, or effect parameters between clips (`Ctrl+Shift+C` / `Ctrl+Shift+V`), apply adjustments across clips, and save reusable custom presets.
- **Diff-Based Undo/Redo:** Every mutation emits an inverse patch (`ADR-0013`), supporting transaction grouping for continuous slider drags and instant undo/redo (`Ctrl+Z` / `Ctrl+Shift+Z`).

### 3.3 Video Stabilization & Multi-Camera Editing

- **Video Stabilization:**
  - Enable **Stabilize** under the **Video → Basic** Inspector panel to run a one-time, cached camera-motion analysis per source file (block matching with robust similarity transform estimation).
  - Choose between **Smooth** (Gaussian camera-path smoothing with adjustable smoothness 0–100%) and **Lock camera (tripod)** modes, with **Auto crop edges** to eliminate black borders automatically.
  - Stabilization runs live as a GPU source pre-transform in `cl-render`, applying identically in both real-time preview and final export.
- **Multi-Camera Editing:**
  - Select two or more video clips on the timeline or in the media bin and create a **Multicam clip**, synced automatically by **audio** (FFT cross-correlation of onset envelopes), **timeline position**, or **first frame**.
  - Open the live **Angle viewer** (`Alt+Shift+V`) to monitor all camera angles simultaneously in a grid.
  - Cut between angles at the playhead using number keys **`1`–`9`** — even live during playback — while preserving one continuous master audio track.

### 3.4 GPU Effects & Transitions

All visual effects and transitions are authored as modular **WGSL shaders + JSON parameter manifests** (`ADR-0010`) and execute directly on the GPU inside the `wgpu` compositor:

- **Real Compositor Thumbnails:** Effect, transition, and filter browser previews are rendered by the actual `wgpu` compositor using a frame from the open project's own footage (or a procedural sample scene when empty) and cached on disk — what you see in the browser matches what renders on the timeline.
- **51 Built-in Video Effects** organized into categories: *Blur, Distortion, Glitch, Lens, Light, Nature, Party,* and *Retro*. Every parameter supports live preview sliders and keyframe animation.
- **42 Built-in Transitions** across *3D, Blur, Camera, Wipe, Slide,* and *Light* categories, applied cleanly at clip boundaries with adjustable duration.
- **Adjustment & Effect Tracks:** Apply effects and color grades non-destructively across multiple underlying tracks.

### 3.5 Color Grading & 3D LUT Filters

Color processing runs in linear **`Rgba16Float`** precision with HDR highlight knee tone-mapping:

- **Basic Tone Controls:** Exposure, contrast, brightness, highlights, shadows, whites, blacks, temperature, tint, saturation, vibrance, sharpness, fade, and vignette.
- **8-Band HSL:** Independent hue, saturation, and luminance controls across eight color ranges.
- **RGB & Luma Curves:** Interactive spline curve editor for master luminance and individual Red, Green, and Blue channels.
- **Color Wheels:** 4-way **Lift / Gamma / Gain / Offset** color wheels for cinematic balance.
- **39 Built-in Procedural 3D LUT Filters** (`33×33×33` trilinear interpolation) across *Featured, Life, Food, Film, Retro, B&W,* and *Cinematic* categories, plus **custom `.cube` LUT import** with intensity control.

### 3.6 Typography, Multilingual Text, Stickers & Captions

- **Native Text Shaping (`cosmic-text` + `swash`):** Full Unicode layout with bidirectional (BiDi) and complex script shaping (`Shaping::Advanced`) supporting Latin, Arabic, Hebrew, Cyrillic, Greek, Devanagari, Thai, CJK, Japanese, and Korean.
- **Rich Text Styling:** Euclidean Distance Transform (EDT) crisp outlines/strokes, outer glow, drop shadows, background boxes, gradients, **44 style presets**, **40 per-glyph/block text animations**, **12 text templates**, and **12 speech bubbles**.
- **Font Management:** 14 bundled open-source font families (`assets/fonts/`, including Inter, Montserrat, Roboto, Cairo, and Noto Color Emoji COLRv1) plus full system font discovery, script filtering, favorites, recents, live font reload, and custom `.ttf` / `.otf` / `.ttc` import. Bundled faces take precedence over same-family system fonts for consistent rendering across machines.
- **Inline On-Canvas Editing:** Double-click any text layer directly inside the player canvas to edit text in place, alongside interactive transform gizmos.
- **Stickers:** 297 built-in color emoji & vector stickers (rendered consistently with bundled COLRv1 Noto Color Emoji on all platforms) plus custom image/SVG/GIF/WebP sticker import.
- **Timed Captions:** Dedicated captions track, searchable list editor with find & replace, automatic legacy character encoding detection (`chardetng`), and **SRT / VTT / LRC** import and native save-dialog export.

### 3.7 Masks, Chroma Key & Compositing

- **17 Blend Modes:** Normal, Multiply, Screen, Overlay, Darken, Lighten, Color Dodge, Color Burn, Hard Light, Soft Light, Difference, Exclusion, Hue, Saturation, Color, Luminosity, and Add.
- **6 SDF Masks:** Split/Linear, Mirror, Circle/Ellipse, Rectangle, Heart, and Star masks with feathering, inversion, corner radius, rotation, and **draggable on-canvas handles** directly in the player.
- **Chroma Key:** GPU green/blue/custom-color keying with an interactive **on-canvas eyedropper**, strength, spill suppression, and shadow preservation.
- **Player Tools:** Zoom (`Ctrl`+wheel), pan (`Space`+drag), interactive transform/crop gizmos, safe-zone guides, alignment grids, aspect ratio presets, preview quality selector, and fullscreen playback (`Ctrl+Shift+F`).

### 3.8 Keyframes, Motion Paths, Motion Blur & Animations

- **Full Property Keyframing:** Animate position, scale, rotation, opacity, crop, color parameters, audio volume, and effect parameters with Linear, Hold, Ease In/Out, and Cubic Bézier interpolation.
- **Keyframe Graph Panel (`Alt+K`):** Inspect and fine-tune timing curves and jump between keyframes (`Alt+J` / `Alt+L`).
- **On-Canvas Spatial Motion Paths:** Visualize and manipulate clip trajectories directly in the preview viewport.
- **Per-Clip Motion Blur:** Configurable shutter angle (`0°–720°`) using 9-sample additive accumulation in `Rgba16Float` across keyframed transforms and clip animations.
- **62 Clip Animations:** Ready-to-use *In*, *Out*, and *Combo* entrance/exit presets.

### 3.9 Speed Controls & Time Manipulation

- **Constant Speed:** Adjust playback rate with automatic optional pitch preservation via WSOLA time-stretching.
- **Speed Curves:** Interactive variable-speed ramp editor for smooth slow-motion and speed-up transitions.
- **Reverse, Freeze Frame & Frame Blending:** Reverse clips, insert freeze frames at the playhead, and enable optical/frame blending for smoother slow motion.

### 3.10 Real-Time Audio Engine, Noise Reduction, Voiceover & Sound Effects

- **Lock-Free Multi-Track Mixer (`cl-audio`):** Real-time audio rendering fed to `cpal` (PipeWire/ALSA on Linux, WASAPI on Windows) via a lock-free `rtrb` ring buffer with runtime output device switching and 30 Hz live stereo VU metering.
- **Audio Noise Reduction:** Built-in STFT spectral-gating denoiser with minimum-statistics noise-floor estimation, upward-only frequency smoothing, and attack/release gain smoothing — reduces hiss, hum, fan, and room noise in real time during both preview and export (adjustable 0–100% strength in the Audio Inspector).
- **Audio DSP:** Keyframed volume automation, equal-power fades, stereo pan, soft limiter, WSOLA pitch-preserving time-stretch (active up to 2× shuttle speed), and **10 Voice Changer presets**.
- **Analysis Tools:** One-click **EBU R128 loudness measurement & normalization** (`ebur128`) and **spectral-flux beat detection** (`realfft`) for rhythmic cut alignment.
- **Audio Extraction & Separation:** Detach audio from video clips (`Ctrl+Shift+S`) or export standalone WAV audio tracks.
- **Voiceover Recorder:** Built-in microphone recording (`cpal` input) with device selection, 3-second countdown, and live input level monitoring.
- **36 Built-in Sound Effects:** Studio-mastered 48 kHz 16-bit PCM WAV effects (*Transitions, Impacts, UI & Clicks, Alerts, Foley, Celebration, Playful*), embedded directly in the binary under **CC0 1.0**.

### 3.11 Export & Hardware Acceleration

- **Video Codecs & Containers:** H.264, H.265/HEVC, AV1, VP9, Apple ProRes, and animated GIF across `.mp4`, `.mov`, `.webm`, and `.gif`.
- **Resolutions & Frame Rates:** Presets from 480p through 4K (plus custom dimensions), standard frame rates (24–60 fps), bitrate presets and custom CBR/VBR control.
- **Hardware Encoding & Decoding:** Automatic runtime probing for **NVIDIA NVENC** (`h264_nvenc`, `hevc_nvenc`, `av1_nvenc`) and Linux **VAAPI** (`h264_vaapi`, `hevc_vaapi`, `av1_vaapi`) with seamless software encoder fallback (`libx264`, `libx265`, `libsvtav1`, `libvpx-vp9`, `prores_ks`). Hardware video decoding is applied automatically for heavy sources (e.g. 4K / 10-bit HEVC).
- **Export Ranges & Still Frames:** Export the full timeline, In/Out range, selected clips only, or capture lossless PNG / JPEG still frames.
- **Live Feedback:** Real-time file size estimation, bounded 8-frame async encoder writer queue, progress bar with cancel support, and post-export *Open Folder* / *Play* actions.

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
- **Typed IPC Contract (`ADR-0012`, `ADR-0017`):** Specta generates TypeScript definitions from Rust structs; CI enforces zero drift via `cargo run -q -p cl-bindings -- --check`.

---

## 5. Keyboard Shortcuts

Flickline ships with a customizable keymap supporting **Flickline Default**, **Premiere-like**, and **Final Cut-like** presets (configurable in **Shortcuts**, `Ctrl+/`).

### General & File

| Action | Shortcut |
|---|---|
| New project | `Ctrl+N` |
| Import media | `Ctrl+I` |
| Save project | `Ctrl+S` |
| Export video | `Ctrl+E` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` |
| Cut / Copy / Paste / Duplicate | `Ctrl+X` / `Ctrl+C` / `Ctrl+V` / `Ctrl+D` |
| Copy / Paste clip attributes | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Select all / Deselect | `Ctrl+A` / `Esc` or `Alt+X` |
| Settings / Shortcuts | `Ctrl+,` / `Ctrl+/` |
| Return to Home / Quit | `Ctrl+Alt+Q` / `Ctrl+Q` |

### Playback & Navigation

| Action | Shortcut |
|---|---|
| Play / Pause | `Space` |
| Play In–Out range | `Shift+Space` |
| Shuttle reverse / stop / forward | `J` / `K` / `L` |
| Step previous / next frame | `Left` / `Right` |
| Jump back / forward 5 frames | `Shift+Left` / `Shift+Right` |
| Jump previous / next edit point | `Up` / `Down` |
| Go to start / end | `Home` / `End` |
| Set In / Out point | `I` / `O` |
| Fullscreen preview / Fit preview | `Ctrl+Shift+F` / `Alt+Shift+Z` |

### Timeline & Clip Editing

| Action | Shortcut |
|---|---|
| Select tool / Blade (split) tool | `A` / `B` |
| Split clip / Split all tracks | `Ctrl+B` / `Ctrl+Shift+B` |
| Trim & delete left / right of playhead | `Q` / `W` |
| Delete / Ripple delete | `Delete` or `Backspace` / `Shift+Delete` |
| Toggle clip enabled | `V` |
| Group / Ungroup clips | `Ctrl+G` / `Ctrl+Shift+G` |
| Create / Explode compound clip | `Alt+G` / `Alt+Shift+G` |
| Separate audio from video | `Ctrl+Shift+S` |
| Add text clip | `Ctrl+T` |
| Speed panel / Speed curve | `Ctrl+R` / `Shift+B` |
| Volume up / down | `Ctrl+Alt+.` / `Ctrl+Alt+,` |
| Nudge clip left / right | `Alt+Left` / `Alt+Right` |
| Move clip track up / down | `Alt+Up` / `Alt+Down` |
| Select clips left / right / under playhead | `[` / `]` / `Shift+X` |

### Timeline Modes, Zoom, Markers & Keyframes

| Action | Shortcut |
|---|---|
| Toggle main-track magnet / snapping | `P` / `N` |
| Toggle A/V linkage / playhead axis | `` ` `` / `S` |
| Zoom in / Zoom out / Fit timeline | `Ctrl+=` / `Ctrl+-` / `Shift+Z` |
| Add marker / Add & edit marker | `M` / `Alt+M` |
| Next / Previous marker | `Shift+M` / `Alt+Shift+M` |
| Toggle Multicam angle viewer | `Alt+Shift+V` |
| Switch multicam angle 1–9 | `1` – `9` |
| Toggle Keyframe graph panel | `Alt+K` |
| Add keyframe | `Shift+=` |
| Previous / Next keyframe | `Alt+J` / `Alt+L` |
| Performance debug overlay | `Ctrl+Alt+Shift+D` |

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
| `WEBKIT_DISABLE_DMABUF_RENDERER` | Linux only: set to `1` to force WebKitGTK compatibility rendering (auto-enabled on NVIDIA + Wayland) |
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
```

---

## 10. Contributing & Hardware Testing

Flickline is community-driven and welcomes Issues and Pull Requests from everyone:

- **Linux & Windows Testing:** Help validate the Linux AppImage, `.deb`, `.rpm`, and portable `.tar.gz`, as well as the Windows installer/portable zip across Debian, Ubuntu, Fedora, Arch, openSUSE, NixOS, Void, Gentoo, Linux Mint, Pop!_OS, derivative distros, and Windows 10/11.
- **GPU & Driver Coverage (NVIDIA, AMD, Intel):** Open an Issue or PR sharing test results for Vulkan/DX12/OpenGL compositing, timeline scrubbing, and hardware export (NVENC/VAAPI) on **NVIDIA**, **AMD**, and **Intel** GPUs across Linux (Wayland / X11) and Windows. Please include your OS/distro, GPU model, driver version, display server (if Linux), and the output of `flickline-cli adapters`.
- **Code, Shaders & Packaging:** Pull Requests for bug fixes, WGSL effects/transitions, UI enhancements, and distribution packaging (AUR, Flatpak, Nix, Winget/Scoop) are always welcome.

---

## 11. Troubleshooting

- **Blank or flickering window on NVIDIA + Wayland (Linux):** Flickline automatically sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` when `/proc/driver/nvidia` and `WAYLAND_DISPLAY` are detected. You can also toggle *Compatibility rendering* under **Settings → Performance** or export `WEBKIT_DISABLE_DMABUF_RENDERER=1` manually.
- **Wrong GPU selected on dual-GPU laptops:** Run `flickline-cli adapters` to list available Vulkan/DX12/GL devices and set `FLICKLINE_ADAPTER=<name>` (or `high` for discrete GPU).
- **Hardware export unavailable:** Verify `ffmpeg -encoders | grep -E "nvenc|vaapi"` (or `ffmpeg.exe -encoders` on Windows) lists a working hardware encoder. Flickline automatically falls back to software encoders (`libx264`, `libx265`, `libsvtav1`, `libvpx-vp9`, `prores_ks`) if hardware acceleration is unavailable.
- **Long-GOP 4K scrubbing feels slow:** Enable proxy generation from the Media panel right-click menu to generate fast intra-frame `.cljpg` editing proxies.
- **Audio device not listed or no sound:** Open **Settings → Audio** to select your active PipeWire/ALSA (Linux) or WASAPI (Windows) output and input devices without restarting Flickline.

---

## 12. Licensing & Third-Party Notices

Flickline is released under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** ([`LICENSE`](../LICENSE)). On Linux, Flickline invokes the system (or Flatpak runtime) FFmpeg. Windows packages include an unmodified, separately executed GPL shared build of FFmpeg from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (`ffmpeg/LICENSE.txt`, source at [ffmpeg.org](https://ffmpeg.org/download.html)). For full third-party dependency licenses and asset attributions (including CC0 sound effects and SIL OFL fonts), see [`docs/LICENSING.md`](LICENSING.md).
