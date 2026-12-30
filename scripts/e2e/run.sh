#!/usr/bin/env bash
# UI regression suite in real WebKitGTK (offscreen): builds the mock UI,
# generates test media + a demo project, and runs every scripts/e2e/*.js.
# Usage: scripts/e2e/run.sh [--no-build]
set -euo pipefail
cd "$(dirname "$0")/../.."
source "$HOME/.cargo/env" 2>/dev/null || true
WORK="${FLICKLINE_E2E_DIR:-${TMPDIR:-/tmp}/flickline-e2e}"
mkdir -p "$WORK"
if [[ "${1:-}" != "--no-build" ]]; then
  pnpm --filter flickline-ui build:mock >/dev/null
fi
[[ -f "$WORK/a.mp4" ]] || ffmpeg -loglevel error -f lavfi -i testsrc2=size=1280x720:rate=30 \
  -f lavfi -i sine=frequency=440 -t 6 -c:v libx264 -pix_fmt yuv420p -c:a aac "$WORK/a.mp4"
[[ -f "$WORK/b.mp4" ]] || ffmpeg -loglevel error -f lavfi -i mandelbrot=size=1280x720:rate=30 -t 4 \
  -c:v libx264 -pix_fmt yuv420p "$WORK/b.mp4"
cargo run -q -p cl-cli --release -- new-project --media "$WORK/a.mp4" "$WORK/b.mp4" --title "Hello" \
  --out "$WORK/demo.json" >/dev/null
# Regressions whose fix is still planned: they must fail, and are reported once they pass.
XFAIL="${FLICKLINE_E2E_XFAIL:-}"
JOBS="${FLICKLINE_E2E_JOBS:-3}"
one() {
  t="$1"; name="$(basename "$t")"
  # The right-to-left check needs the Arabic interface.
  lang=en; [[ "$name" == rtl.js ]] && lang=ar
  if out=$(FLICKLINE_LANG=$lang python3 scripts/ui-harness.py "$t" "$WORK/demo.json" 2>/dev/null); then
    [[ " $XFAIL " == *" $name "* ]] && { echo "XPASS $name (remove it from XFAIL)"; return 1; }
    echo "PASS $name"
  elif [[ " $XFAIL " == *" $name "* ]]; then
    echo "XFAIL $name"
  else
    printf 'FAIL %s\n%s\n' "$name" "$(sed -n '/^{/,$p' <<<"$out")"
    return 1
  fi
}
export -f one
export WORK XFAIL
printf '%s\0' scripts/e2e/*.js | xargs -0 -n1 -P"$JOBS" bash -c 'one "$1" || exit 1' _
