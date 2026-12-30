## Flickline — Offline GPU-Accelerated Video Editor for Linux & Windows

Fast, 100% offline multi-track video editor built with Rust + `wgpu` and SolidJS + Tauri 2. Includes video stabilization, multi-camera editing, scene-change splitting, silence removal, audio noise reduction, 51 GPU effects, 42 transitions, 39 3D LUT filters, full color grading, styled text & captions, light & dark themes, and hardware-accelerated export.

### What's new
The update system is new. Updating takes one click.

- **No more passwords.** On Fedora, Debian, Ubuntu and similar systems the update installs without asking. Each package is checked against the Flickline signature first.
- **Opens again by itself.** Flickline saves your project, closes, replaces the old version and opens the new one.
- **Fixed: updates failed on current Fedora versions** (RPM 6) with "does not verify: no signature", after several password prompts.
- **Downloads continue** after a lost connection instead of starting over.
- **Windows:** the update waits for FFmpeg to close and removes the files of the old version.

### Updating from v1.0.0 or earlier
The old version still uses the old update system, so this one time:

- **Fedora (and other systems with RPM 6):** download the `.rpm` below and run `sudo dnf install ./Flickline-linux-x86_64.rpm`.
- **Windows, AppImage, Debian and Ubuntu:** use **Update now** in the app, or download the file below. A password may be needed on Debian and Ubuntu.
- Your projects and settings stay as they are.

### Direct One-Click Downloads

#### Linux (x86_64)

Built on **Ubuntu 22.04 LTS (glibc 2.35)** for broad compatibility across modern x86_64 Linux distributions (Ubuntu, Debian, Fedora, Arch, Manjaro, openSUSE, Linux Mint, Pop!_OS, Rocky/AlmaLinux, NixOS, Void, Gentoo, and more).

| Package | Supported Distributions | How to Use |
|---|---|---|
| **`Flickline-linux-x86_64.AppImage`** | **Universal — All Linux distros** | Download, run `chmod +x Flickline-linux-x86_64.AppImage && ./Flickline-linux-x86_64.AppImage` (or double-click) |
| **`Flickline-linux-amd64.deb`** | Debian 12+, Ubuntu 22.04+, Linux Mint, Pop!_OS, Zorin, elementary | `sudo apt install ./Flickline-linux-amd64.deb` |
| **`Flickline-linux-x86_64.rpm`** | Fedora 38+, RHEL 9+, Rocky/AlmaLinux, openSUSE | `sudo dnf install ./Flickline-linux-x86_64.rpm` |
| **`Flickline-linux-x86_64.tar.gz`** | Arch Linux, EndeavourOS, CachyOS, Gentoo, Void, & CLI users | Extract & run `./flickline` or `./install.sh` (includes `flickline-cli`) |

> **Linux requirement:** `ffmpeg` installed on your system (`sudo apt install ffmpeg` / `sudo dnf install ffmpeg-free` / `sudo pacman -S ffmpeg`).

#### Windows (10 / 11, x64)

| Package | Format | How to Use |
|---|---|---|
| **`Flickline-windows-x64-setup.exe`** | **Installer (NSIS)** | Per-user installer (no admin rights required); installs WebView2 runtime if missing |
| **`Flickline-windows-x64-portable.zip`** | **Portable Archive** | Unzip anywhere and run `flickline.exe` (includes `flickline-cli.exe`) |

> **Bundled FFmpeg on Windows:** Windows packages include an unmodified, separately executed GPL shared build of FFmpeg ([BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), license in `ffmpeg/LICENSE.txt`, source at [ffmpeg.org](https://ffmpeg.org/download.html)) — nothing else to install.

Verify downloads with `SHA256SUMS.txt`. See [`docs/DOCUMENTATION.md`](https://github.com/sohaib572010-cmd/flickline/blob/main/docs/DOCUMENTATION.md) for full documentation.
