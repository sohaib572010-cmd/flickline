# ADR-0016: Development shim for building the GUI stack without -devel packages

Status: accepted (2026-11-30) — development only

## Context
The machine has the *runtime* libraries of WebKitGTK 2.54, GTK 3, libsoup 3, D-Bus and ALSA,
but not their development packages, and agents cannot use sudo. Without them `src-tauri` and
the cpal backend could not be built, so nothing in the shell could be verified.

## Observation
The Rust `-sys` crates in that stack (gtk-rs 0.19, webkit2gtk-rs, soup3, javascriptcore,
libdbus-sys, alsa-sys) ship **pre-generated bindings**. Their build scripts only ask
pkg-config for a version and link flags; nothing is compiled against C headers. Linking needs
only an unversioned `libX.so` to point at the runtime `libX.so.N`.

## Decision
`scripts/dev-shim.sh` writes minimal `.pc` files (version from `rpm -q`, `-L<shim>/lib -lX`)
and `libX.so -> /usr/lib64/libX.so.N` symlinks into `~/.cache/flickline-devshim`, and prints the
`PKG_CONFIG_PATH`/`LIBRARY_PATH` exports. Real `.pc` files always win (a module is skipped when
pkg-config already finds it without the shim), so the shim becomes a no-op once the owner
installs the packages.

## Limits
* **FFmpeg is not covered**: `ffmpeg-sys-next` runs bindgen on the FFmpeg headers (needs
  `ffmpeg-devel` + `clang-devel`), so the `native` media backend stays blocked.
* Release builds and packaging must use the real -devel packages (README `dnf install` line).
* Discovered while doing this: tao 0.38 (Tauri 2.13) links `libdbus-1`, so `dbus-devel` is
  required in addition to the PLAN §25 list.
