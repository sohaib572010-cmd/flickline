# ADR-0017: IPC command bindings without tauri-specta; portal file dialogs

Status: accepted (2026-11-30); amends ADR-0012

## Context
ADR-0012 planned `tauri-specta` for command bindings. The tauri-specta 2.x line pins its own
specta release candidate, incompatible with the `specta =2.0.0-rc.28` + `specta-typescript
0.0.15` pair that generates the model bindings (`cl-bindings`). Separately, Tauri 2.13 moved to
gtk-rs 0.19 while `tauri-plugin-dialog`'s default GTK backend (`rfd` gtk3) still links
gtk-sys 0.18; both cannot be linked into one binary (`links = "gtk-3"`).

## Decision
* **Types** stay generated from Rust (`pnpm bindings`, checked for staleness). The command
  surface is the hand-written `ui/src/core/ipc/tauri.ts` (one method per command, typed with the
  generated model types). `src-tauri/src/commands.rs` mirrors it one-to-one; parameter names
  match the UI's camelCase keys via Tauri's automatic conversion. A UI unit test asserts that
  every `invoke('…')` name in `tauri.ts` is registered in `src-tauri/src/main.rs`.
* **File dialogs** use the plugin's `xdg-portal` backend (`default-features = false`). This also
  matches PLAN §22 (Flatpak uses portals for file pickers) and avoids a second GTK binding.

## Consequences
Revisit tauri-specta when a release supports the specta version used by `cl-bindings`.
