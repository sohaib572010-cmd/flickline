# ADR-0014: Isolating crates that need missing system libraries

Status: accepted (2026-11-29)

`src-tauri` (WebKitGTK/GTK/libsoup), `ffmpeg-next` (FFmpeg headers) and `cpal` (ALSA) need
development packages that are not installed yet. The Cargo workspace excludes `src-tauri`
(built with `--manifest-path src-tauri/Cargo.toml`), and `cl-media`/`cl-audio` gate their
native backends behind features (`native`, `output`) that default off. Everything else
builds, lints and tests without them; the CLI backend (ADR-0004) keeps rendering/export
working end to end.
