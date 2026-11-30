#!/usr/bin/env bash
# Builds cl-model as WebAssembly for the UI mock backend (ADR-0005).
set -euo pipefail
cd "$(dirname "$0")/.."
source "$HOME/.cargo/env" 2>/dev/null || true
cargo build -q -p cl-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir ui/src/core/wasm --out-name cl_wasm target/wasm32-unknown-unknown/release/cl_wasm.wasm
echo "wasm written to ui/src/core/wasm"
