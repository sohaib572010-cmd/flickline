<p align="center">
  <img src="packaging/icons/flickline.png" alt="Flickline Logo" width="112" />
</p>

<h1 align="center">Flickline</h1>

<p align="center">
  <strong>A fast, offline, GPU-accelerated video editor for Linux and Windows.</strong><br />
  <a href="https://flickline.org/"><strong>flickline.org</strong></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-222226?style=flat-square&logo=linux&logoColor=white" alt="Linux | Windows" />
  <img src="https://img.shields.io/badge/engine-Rust%20%2B%20wgpu-00c3cc?style=flat-square&logo=rust&logoColor=white" alt="Rust + wgpu" />
  <img src="https://img.shields.io/badge/UI-SolidJS%20%2B%20Tauri%202-ff8a1f?style=flat-square&logo=tauri&logoColor=white" alt="SolidJS + Tauri 2" />
  <img src="https://img.shields.io/badge/license-GPLv3-blue?style=flat-square" alt="GNU GPL v3.0 or later" />
</p>

<p align="center">
  Multi-track timeline with ripple, roll, slip and slide tools, linked sound, a source monitor, keyframes, 51 GPU effects, 42 transitions, 39 LUT filters, color grading with scopes, masks, mattes, chroma key, text written directly on the canvas, captions (SRT/VTT/LRC), speed curves, an audio mixer with effects and ducking, video stabilization, multi-camera editing, background export with hardware encoding, OpenTimelineIO / FCPXML / EDL, and an English and Arabic interface.<br />
  <strong>No account. No cloud. No AI bloat. No telemetry.</strong>
</p>

<p align="center">
  <img src="docs/screenshots/editor-workspace.png" alt="Flickline Main Editing Workspace" width="100%" />
</p>

> Flickline is an independent open-source project and is not affiliated with CapCut or ByteDance.

---

## Download

### Linux

Ready to use out of the box — **you do not need Rust, Node.js, or any development libraries** to run Flickline. Just download the package for your distribution below and make sure `ffmpeg` is installed on your system.

Prebuilt on Ubuntu 22.04 LTS (`glibc 2.35`) for broad compatibility across modern x86_64 Linux distributions.

<p align="center">
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.AppImage">
    <img src="https://img.shields.io/badge/Download-Universal%20AppImage-00c3cc?style=for-the-badge&logo=linux&logoColor=white" alt="Download Universal AppImage" />
  </a>
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-amd64.deb">
    <img src="https://img.shields.io/badge/Download-.deb%20(Ubuntu%2FDebian)-d70a53?style=for-the-badge&logo=debian&logoColor=white" alt="Download .deb" />
  </a>
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.rpm">
    <img src="https://img.shields.io/badge/Download-.rpm%20(Fedora%2FopenSUSE)-3c6eb4?style=for-the-badge&logo=fedora&logoColor=white" alt="Download .rpm" />
  </a>
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.tar.gz">
    <img src="https://img.shields.io/badge/Download-.tar.gz%20(Arch%2FPortable)-1793d1?style=for-the-badge&logo=archlinux&logoColor=white" alt="Download Portable tar.gz" />
  </a>
</p>

| Package | Supported Distributions | Quick Start |
|---|---|---|
| [**AppImage** (Universal)](https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.AppImage) | **All Linux distros** (Ubuntu, Debian, Fedora, Arch, Manjaro, openSUSE, Mint, Pop!_OS, NixOS, Void, Gentoo, etc.) | `chmod +x Flickline-linux-x86_64.AppImage && ./Flickline-linux-x86_64.AppImage` |
| [**Debian Package** (`.deb`)](https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-amd64.deb) | Debian 12+, Ubuntu 22.04+, Linux Mint, Pop!_OS, Zorin OS, elementary OS | `sudo apt install ./Flickline-linux-amd64.deb` |
| [**RPM Package** (`.rpm`)](https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.rpm) | Fedora 38+, RHEL 9+, Rocky/AlmaLinux, CentOS Stream, openSUSE | `sudo dnf install ./Flickline-linux-x86_64.rpm` |
| [**Portable Archive** (`.tar.gz`)](https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-linux-x86_64.tar.gz) | Arch Linux, EndeavourOS, CachyOS, Gentoo, Void, & CLI users (includes `flickline-cli`) | Extract and run `./flickline` or `./install.sh` |

> **Runtime requirement:** Only `ffmpeg` is required on your system (pulled in automatically by `.deb` and `.rpm`; for AppImage or `.tar.gz`, install via `sudo apt install ffmpeg`, `sudo dnf install ffmpeg-free`, or `sudo pacman -S ffmpeg`).

### Windows (10 / 11, x64)

<p align="center">
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-windows-x64-setup.exe">
    <img src="https://img.shields.io/badge/Download-Windows%20Installer%20(.exe)-0078d4?style=for-the-badge&logo=windows&logoColor=white" alt="Download Windows installer" />
  </a>
  <a href="https://github.com/sohaib572010-cmd/flickline/releases/latest/download/Flickline-windows-x64-portable.zip">
    <img src="https://img.shields.io/badge/Download-Windows%20Portable%20(.zip)-005a9e?style=for-the-badge&logo=windows&logoColor=white" alt="Download Windows portable zip" />
  </a>
</p>

- **Installer:** run `Flickline-windows-x64-setup.exe` (per-user install, no admin rights needed).
- **Portable:** unzip `Flickline-windows-x64-portable.zip` anywhere and run `flickline.exe`.
- FFmpeg is **bundled** — nothing else to install. Uses the WebView2 runtime that ships with Windows 10/11 (the installer adds it if missing).

Verify downloads with [`SHA256SUMS.txt`](https://github.com/sohaib572010-cmd/flickline/releases/latest/download/SHA256SUMS.txt) or browse [all releases](https://github.com/sohaib572010-cmd/flickline/releases).

---

## Showcase

### Effects, Transitions & Real-Time GPU Shaders
Apply from **51 built-in WGSL video effects** (Blur, Distortion, Glitch, Lens, Light, Nature, Party, Retro) and **42 transitions** (3D, Blur, Camera, Wipe, Slide, Light) with live parameter sliders and keyframe animation.

<p align="center">
  <img src="docs/screenshots/effects-transitions.png" alt="Flickline Video Effects and Special Effects Inspector" width="100%" />
</p>

### Color Grading & 3D LUT Filters
Grade footage with **Lift / Gamma / Gain / Offset color wheels**, **RGB & Luma curves**, **8-band HSL**, basic tone controls, and **39 procedural 3D LUT filters** — plus custom `.cube` LUT import.

<p align="center">
  <img src="docs/screenshots/color-grading.png" alt="Flickline Color Grading Wheels and LUT Filters" width="100%" />
</p>

### Typography, Text Effects & Captions
Design titles with bundled open-source fonts, styled text presets (solid, outline, shadow, neon, box, gradient), on-canvas transform gizmos, enter/exit/loop animations, and timed **SRT / VTT / LRC** captions.

<p align="center">
  <img src="docs/screenshots/text-captions.png" alt="Flickline Text Effects and Typography Inspector" width="100%" />
</p>

### Export & Project Hub

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/export-dialog.png" alt="Flickline Export Dialog" width="100%" />
      <p align="center"><strong>Hardware-Accelerated Export</strong><br /><sub>1080p / 4K, H.264, H.265, AV1, VP9, ProRes &amp; GIF with VAAPI/NVENC support and live size estimation.</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/home-screen.png" alt="Flickline Project Home Screen (Dark)" width="100%" />
      <p align="center"><strong>Offline Project Hub</strong><br /><sub>Clean local project management with cover thumbnails, search, sorting, grid/list views, and canvas presets.</sub></p>
    </td>
  </tr>
</table>

### Light & Dark Themes

Switch seamlessly between **Dark**, **Light**, and **Match system** themes from the top bar or Settings — every panel, control, and the virtualized timeline canvas adapts automatically.

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/editor-workspace-light.png" alt="Flickline Editor Workspace in Light Mode" width="100%" />
      <p align="center"><strong>Light Mode Workspace</strong></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/home-screen-light.png" alt="Flickline Project Hub in Light Mode" width="100%" />
      <p align="center"><strong>Light Mode Project Hub</strong></p>
    </td>
  </tr>
</table>

---

## Highlights

- **Live Editing**: dragging, sliders and typing are drawn at once and rendered while you move; one gesture is one undo step.
- **Text on the Canvas**: double-click and type, with styles per word, Arabic and other right-to-left scripts, and the exact line breaks of the export.
- **Linked Timeline Editing**: ripple, roll, slip, slide, J and L cuts, markers, solo, compounds that open in place, and a source monitor for three-point editing.
- **Mixer**: faders, equaliser, compressor, reverb and more per clip or track, ducking under speech, voice-over takes.
- **Export Queue**: exports run in the background while you go on editing.
- **Video Stabilization**: one-time camera-motion analysis per clip, smooth or tripod-lock modes with automatic edge cropping — applied live on the GPU in preview and export.
- **Multi-Camera Editing**: sync angles by audio, timeline position or first frame; cut between angles with keys 1–9 (even during playback) in a live angle viewer, with one continuous master audio track.
- **Smart Editing Tools**: split clips at scene changes, remove silences with ripple delete (jump cuts), and reduce hiss/hum/room noise on voice recordings.
- **Your Interface**: light and dark themes, size 80–150 %, English and Arabic, command palette, changeable shortcuts.
- **Rust + `wgpu` Compositor**: Vulkan / OpenGL GPU rendering pipeline (DirectX 12 on Windows) with WGSL shaders for effects, transitions, masks, chroma key, and color grading (`crates/cl-render`).
- **Precision Timeline**: Flick-based exact timing (no floating-point drift), main-track magnet & A/V linkage, ripple/roll/slip trimming, filmstrip thumbnails, real-time audio waveforms, markers, compound clips, and diff-based undo/redo (`crates/cl-model`).
- **Real-Time Audio Engine**: Lock-free multi-track mixer, real-time device playback via `cpal` (PipeWire/ALSA), time-stretch with pitch preservation, voice FX, 36 bundled CC0 sound effects, beat detection, and EBU R128 loudness normalization (`crates/cl-audio`).
- **Headless CLI**: Scriptable `flickline-cli` for probing media, assembling projects, rendering single GPU frames, proxy generation, benchmarking, and headless video export (`crates/cl-cli`).
- **Privacy First**: 100% local execution. Projects, autosaves, backups, and media stay strictly on your machine.

---

## Contributors

Contributions of all kinds are warmly welcome! Whether you are testing packages on Linux or Windows, optimizing WGSL shaders, or spotting rough edges, your feedback helps make Flickline rock-solid everywhere.

### How You Can Help

- **Test Across Linux & Windows:** Try the Linux AppImage, `.deb`, `.rpm`, and portable `.tar.gz`, or the Windows installer/portable zip on your machine (Ubuntu, Debian, Fedora, Arch, Manjaro, openSUSE, Linux Mint, Pop!_OS, NixOS, Void, Gentoo, Windows 10/11, etc.) and [open an Issue](https://github.com/sohaib572010-cmd/flickline/issues) if you encounter packaging, dependency, audio, or desktop-integration problems.
- **Test Across GPUs & Drivers (NVIDIA, AMD, Intel):** GPU compositing (`wgpu`) and hardware-accelerated export (NVENC / Quick Sync / AMF / VAAPI) behave differently across vendors and graphics APIs (Vulkan / DirectX 12 / OpenGL, Wayland / X11). Reports from **NVIDIA**, **AMD**, and **Intel** hardware are especially valuable — please include your OS/distro, GPU model, driver version, display server (if Linux), and the output of `flickline-cli adapters`.
- **Submit Pull Requests:** Bug fixes, performance improvements, new WGSL effects or transitions, UI/UX polish, packaging recipes (e.g. AUR / Flatpak / Nix), and documentation improvements are all welcome via [Pull Requests](https://github.com/sohaib572010-cmd/flickline/pulls).

Before opening a PR, please check that formatting, lints, and tests pass (see [Tests & Verification](#tests--verification) below).

---

## Building from Source

> **Note for end users:** You only need the tools below if you want to compile Flickline from source or contribute code. If you simply want to run Flickline, use the prebuilt packages in [Download](#download) above — no Rust, Node.js, or `-dev`/`-devel` packages are required.

### Build Prerequisites

- Rust toolchain (pinned in [`rust-toolchain.toml`](rust-toolchain.toml)): install via [rustup](https://rustup.rs).
- Node.js 22+, `pnpm` 10, and `ffmpeg` / `ffprobe` on `PATH`.
- System development headers:

**Fedora**
```bash
sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel javascriptcoregtk4.1-devel \
    openssl-devel librsvg2-devel libappindicator-gtk3-devel libxdo-devel dbus-devel \
    alsa-lib-devel pipewire-devel ffmpeg
```

**Ubuntu / Debian**
```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
    libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    libxdo-dev libdbus-1-dev libasound2-dev ffmpeg pkg-config
```

**Arch Linux**
```bash
sudo pacman -S --needed webkit2gtk-4.1 gtk3 libsoup3 librsvg libappindicator-gtk3 \
    xdotool dbus alsa-lib ffmpeg pkgconf
```

### Desktop App (Tauri 2)
```bash
pnpm install
pnpm build                              # Build the SolidJS frontend bundle

cd src-tauri
cargo run --release                     # Launch Flickline desktop app
```

Feature flags for `src-tauri`:
- `output` *(default)*: real-time audio output via `cpal` (PipeWire / ALSA).
- `native`: in-process FFmpeg decoding with VAAPI/CUDA hardware acceleration (requires `ffmpeg-devel` + `clang-devel`). Without `native`, Flickline uses the FFmpeg CLI backend (`ADR-0004`).

> **Without `-devel` packages (development only):** If runtime libraries are present without `-devel` headers, run `eval "$(scripts/dev-shim.sh)"` before `cargo run` in `src-tauri/` (`ADR-0016`).

### Browser UI Mode (WASM Model)
Run the UI directly in a browser against the real Rust editing model compiled to WebAssembly (`ADR-0005`):
```bash
pnpm wasm          # Rebuild ui/src/core/wasm after editing cl-model
pnpm dev:mock      # Opens at http://localhost:1420
```

### Command Line (`flickline-cli`)
```bash
cargo run -p cl-cli --release -- --help
cargo run -p cl-cli --release -- probe clip.mp4
cargo run -p cl-cli --release -- new-project --media clip1.mp4 clip2.mp4 --title "Hello" --transition tr.mix --out demo.json
cargo run -p cl-cli --release -- render-frame demo.json --time 00:00:02:00 --out frame.png
cargo run -p cl-cli --release -- export demo.json --preset 1080p-h264 --out demo.mp4
cargo run -p cl-cli --release -- bench --help    # render, scrub, model, playback, decode
```

---

## Tests & Verification

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace           # or: cargo test --workspace
pnpm typecheck && pnpm lint && pnpm test && pnpm build
scripts/e2e/run.sh                      # UI regression suite in offscreen WebKitGTK
scripts/verify-export.py                # exports a 60 s showcase project in every format and measures the files

# Tauri shell checks
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

The Rust test suite includes 10,000-case property tests of the editing model (`PROPTEST_CASES=1000` for shorter runs), golden-image tests of the `wgpu` renderer, frame-accurate seek verification, `ffprobe` export validation, and end-to-end playback/autosave/export tests.

---

## Architecture & Documentation

See [**`docs/DOCUMENTATION.md`**](docs/DOCUMENTATION.md) for the complete user & architecture guide, [`docs/adr/`](docs/adr/) for architectural decision records, and [`docs/PROGRESS.md`](docs/PROGRESS.md) for verified benchmarks and build status.

| Path | Contents |
|---|---|
| `crates/cl-core` | Exact time (flicks), IDs, rationals, geometry, color types |
| `crates/cl-model` | Project model, commands, diff-based undo/redo, frame evaluation (also compiled to WASM) |
| `crates/cl-media` | Media probing, decoding, frame caches, filmstrips, waveforms, proxies |
| `crates/cl-render` | `wgpu` GPU compositor, WGSL effects/transitions runtime, `cosmic-text` renderer |
| `crates/cl-audio` | Multi-track mixer, DSP, time-stretch, voice FX, EBU R128 loudness, beat detection, audio output |
| `crates/cl-engine` | Playback scheduler, audio clock sync, preview frame transport |
| `crates/cl-export` | Export pipeline, hardware/software encoder selection |
| `crates/cl-assets` | Built-in effects, transitions, 3D LUT recipes, SFX, stickers, text presets |
| `crates/cl-project-io` | Persistence, autosave, backups, crash recovery, migrations, SRT/VTT/LRC captions |
| `crates/cl-app` | Headless application core wrapped by the desktop shell |
| `crates/cl-update` | Release manifest, package signatures, and the helper that installs `.rpm` and `.deb` updates |
| `crates/cl-cli` | `flickline-cli` headless tool (probe, render, export, benchmarks) |
| `crates/cl-wasm`, `crates/cl-bindings` | WebAssembly model for browser mock mode & Specta TypeScript type generation |
| `src-tauri/` | Tauri 2 desktop shell, IPC commands, events, `cl-frame://` & `cl-media://` custom schemes |
| `ui/` | SolidJS + TypeScript reactive desktop interface |
| `assets/` | Bundled effects, transitions, LUTs, CC0 sound effects, and open-source fonts |
| `packaging/` | Linux `.desktop` entry, AppStream metainfo, application icon, install scripts, Flatpak manifest |

---

## Licensing

Flickline is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`docs/LICENSING.md`](docs/LICENSING.md) for full third-party attributions and asset licenses. On Linux, Flickline uses the system (or Flatpak runtime) FFmpeg. The Windows packages include an unmodified, separately executed GPL build of FFmpeg ([BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), license in `ffmpeg/LICENSE.txt`, source at [ffmpeg.org](https://ffmpeg.org/download.html)).
