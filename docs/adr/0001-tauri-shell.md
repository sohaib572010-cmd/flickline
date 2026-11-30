# ADR-0001: Tauri 2 shell

Status: accepted (2026-11-29)

## Context
Flickline needs a desktop shell with a rich UI and a native, GPU-heavy media engine.

## Decision
Use Tauri 2 (Rust + system WebView, WebKitGTK 4.1 on Linux). The UI is TypeScript/SolidJS
in the WebView; all media work is Rust (ADR-0002).

## Consequences
Small binary, a single language for the engine, no duplicated media stack. WebKitGTK
quirks (DMABUF renderer on NVIDIA/Wayland) are handled by a compatibility setting
(PLAN §22). Electron was rejected (bundle size, a second media stack in Node).
