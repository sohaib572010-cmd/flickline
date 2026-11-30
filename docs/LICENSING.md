# Cutline Licensing & Third-Party Attribution

## Project License

The workspace is currently marked **MPL-2.0** (`Cargo.toml` `[workspace.package]`). The final project license is the owner's decision (see `docs/PLAN.md` §24).

Cutline is an independent, offline open-source project and is **not affiliated with CapCut or ByteDance**. It does not bundle or redistribute any CapCut trademarks, icons, shaders, fonts, stickers, or media assets.

## Media Codecs & FFmpeg

Cutline does **not** statically link or bundle FFmpeg, `libx264`, `libx265`, or any GPL-licensed codec libraries:

- **CLI backend (default, ADR-0004)**: invokes the user's system or Flatpak runtime `ffmpeg` / `ffprobe` binaries over subprocess pipes.
- **Native backend (`--features native`)**: dynamically links against the system or Flatpak `org.freedesktop.Platform.ffmpeg-full` shared libraries (`libavformat`, `libavcodec`, `libavutil`, `libswscale`, `libswresample`).

Note that `libx264` and `libx265` are GPL-licensed; distributions enabling them ship them under the GPL separately from Cutline.

## Bundled Content (`assets/`)

- **Video effects (51 WGSL shaders + JSON manifests)**: original Cutline work.
- **Transitions (42 WGSL shaders + JSON manifests)**: original Cutline work.
- **Filter LUTs (39 procedural 33³ recipes)**: generated procedurally from original Cutline color recipes (`cl-assets`).
- **Clip & text animations, style presets, templates, bubbles**: original Cutline definitions (`assets/animations/`, `cl-assets`).
- **Sound effects (21 WAV files in `assets/sfx/`)**: procedurally synthesized original work, dedicated under **CC0 1.0** (see `assets/sfx/LICENSE.txt`).
- **Built-in stickers**: rendered from system Unicode Emoji / symbol fonts (e.g. Noto Emoji, SIL OFL 1.1 / Apache-2.0) and procedural vector shapes.
- **Optional fonts (`scripts/fetch-fonts.sh`)**: downloads SIL OFL 1.1 / Apache-2.0 fonts from Google Fonts with their accompanying `OFL.txt` / `LICENSE.txt` files.

## Key Third-Party Dependencies

### Rust Backend

| Crate | License | Role |
|---|---|---|
| `tauri`, `tauri-plugin-dialog`, `tauri-plugin-fs`, `tauri-plugin-opener` | MIT OR Apache-2.0 | Desktop shell & XDG portals |
| `wgpu` | MIT OR Apache-2.0 | Vulkan/GL GPU compositor |
| `glam`, `bytemuck` | MIT OR Apache-2.0 | Math & GPU uniform packing |
| `cosmic-text`, `swash`, `fontdb` | MIT OR Apache-2.0 | Text shaping, layout & glyph rasterization |
| `cpal`, `rtrb`, `ebur128`, `realfft` | MIT OR Apache-2.0 | Real-time audio I/O, lock-free ring, EBU R128 loudness & FFT |
| `image`, `resvg` | MIT OR Apache-2.0 | Image & SVG decoding |
| `serde`, `serde_json`, `specta`, `uuid`, `indexmap`, `arc-swap`, `crossbeam-channel`, `rayon`, `tokio`, `tracing`, `thiserror`, `anyhow` | MIT OR Apache-2.0 | Core runtime, concurrency & serialization |
| `chardetng`, `encoding_rs` | MIT OR Apache-2.0 | Legacy subtitle encoding detection |

### Frontend (`ui/`)

| Package | License | Role |
|---|---|---|
| `solid-js` | MIT | Fine-grained reactive UI framework |
| `lucide-solid` | ISC | Icon set |
| `@tauri-apps/api`, `@tauri-apps/plugin-dialog` | MIT OR Apache-2.0 | Tauri IPC & portal bindings |
| `vite`, `typescript`, `vitest`, `eslint`, `prettier` | MIT / Apache-2.0 | Build, typecheck, lint & test tooling |
