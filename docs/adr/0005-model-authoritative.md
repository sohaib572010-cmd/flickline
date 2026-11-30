# ADR-0005: The project model is authoritative in Rust

Status: accepted (2026-11-29)

All mutations are `Command`s applied by a single writer (`cl_model::Editor`). The UI holds a
normalized mirror store updated by revisioned `EntityChange` patches; on a revision gap it
requests a snapshot. Interactive drags are previewed optimistically in TS and committed as
one command (or a transaction) on release.

The same `cl-model` crate is compiled to WebAssembly (`cl-wasm`) and powers the UI's mock
backend (`pnpm dev:mock`) and UI tests, so the browser-only UI runs the real editing rules.
