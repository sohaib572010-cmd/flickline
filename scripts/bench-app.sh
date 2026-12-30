#!/usr/bin/env bash
# Latency bench of the real application (plan §3): builds the shell with the
# bench UI, runs it in a headless compositor with throw-away directories on a
# small and a 1000-clip project, and compares input → screen latency with the
# targets. Results: docs/bench/app.json (with --save).
#
# Usage: scripts/bench-app.sh [--no-build] [--release] [--save] [small|large|all]
# The default build skips LTO (much faster to rebuild); --release measures the
# shipped optimisation level.
set -euo pipefail
cd "$(dirname "$0")/.."
source "$HOME/.cargo/env" 2>/dev/null || true
BUILD=1; SAVE=0; WHICH=all; PROFILE=quick
for a in "$@"; do case "$a" in --no-build) BUILD=0;; --save) SAVE=1;; --release) PROFILE=release;; *) WHICH=$a;; esac; done
BIN=target/tauri/bench/flickline-bench
if [[ $BUILD == 1 ]]; then
  eval "$(scripts/dev-shim.sh)"
  (cd ui && pnpm exec tsc --noEmit) # the bundler does not notice missing imports
  pnpm --filter flickline-ui build:bench >/dev/null 2>&1
  (cd src-tauri && TAURI_CONFIG='{"build":{"frontendDist":"../ui/dist-bench"}}' \
    cargo build -q --profile "$PROFILE" -j 4 --features bench)
  mkdir -p target/tauri/bench && cp "target/tauri/$PROFILE/flickline" "$BIN"
  # The next normal build must not pick up the bench UI.
  touch src-tauri/build.rs
  cargo build -q --release -j 4 -p cl-cli
fi
CLI=target/release/flickline-cli
WORK=$(mktemp -d /tmp/flickline-bench.XXXXXX)
trap 'rm -rf "$WORK"' EXIT
MEDIA="${TMPDIR:-/tmp}/flickline-bench-media"
[[ -f "$MEDIA/long_1080p30.mp4" ]] || $CLI gen-media --out "$MEDIA" --seconds 20 >/dev/null
$CLI new-project --out "$WORK/small.json" --title "Hello" --media "$MEDIA/long_1080p30.mp4" >/dev/null
$CLI gen-stress --clips 1000 --tracks 20 --out "$WORK/large.json" --media "$MEDIA/long_1080p30.mp4" >/dev/null
fail=0
run_one() {
  local name=$1 home="$WORK/$1"
  local id; id=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['id'])" "$WORK/$name.json")
  mkdir -p "$home/v/Flickline/Projects/$id" "$home/run"
  cp "$WORK/$name.json" "$home/v/Flickline/Projects/$id/project.json"
  env HOME="$home" XDG_CONFIG_HOME="$home/c" XDG_CACHE_HOME="$home/ca" XDG_DATA_HOME="$home/d" XDG_STATE_HOME="$home/s" \
    XDG_VIDEOS_DIR="$home/v" FLICKLINE_BENCH_PROJECT="$id" GDK_BACKEND=wayland RUST_LOG=warn \
    timeout -k 5 85 mutter --headless --wayland --no-x11 --virtual-monitor 1600x900@60 \
    --wayland-display "flick-bench-$$" -- "$PWD/$BIN" >"$WORK/$name.log" 2>&1 || true
  if ! grep -a '^BENCH ' "$WORK/$name.log" | sed 's/^BENCH //' > "$WORK/$name.out" || [[ ! -s "$WORK/$name.out" ]]; then
    echo "$name: no result"; tail -20 "$WORK/$name.log"; fail=1; echo '{"error":"no result"}' > "$WORK/$name.out"
  fi
}
[[ $WHICH == large ]] || run_one small
[[ $WHICH == small ]] || run_one large
python3 scripts/bench-app-report.py "$WORK" "$SAVE" || fail=1
exit $fail
