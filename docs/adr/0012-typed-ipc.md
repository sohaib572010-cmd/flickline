# ADR-0012: Type-safe IPC

Status: accepted (2026-11-29)

TS types are generated from Rust with `specta` 2.0.0-rc.28 + `specta-typescript` 0.0.15
(`cargo run -p cl-bindings` → `ui/src/core/ipc/bindings.ts` and `model.ts`).
`specta_serde::PhasesFormat` is used so `#[serde(default)]` fields are required in the
*serialize* (wire-out) shape; `model.ts` re-exports `X_Serialize as X`. `Time` and other
i64/u64 fields are exported as `number` (safe, ADR-0006). `gen-bindings --check` fails when
the files are stale (CI). Tauri command bindings come from `tauri-specta` in `src-tauri`.
