#!/usr/bin/env bash
# Fetches the SIL OFL fonts listed in docs/PLAN.md §20 into assets/fonts/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/assets/fonts"
mkdir -p "$OUT"

BASE="https://raw.githubusercontent.com/google/fonts/main/ofl"

fetch() {
  local dir="$1" file="$2"
  echo "Fetching $dir/$file..."
  mkdir -p "$OUT/$dir"
  curl -fsSL "$BASE/$dir/$file" -o "$OUT/$dir/$file"
  if [[ ! -f "$OUT/$dir/OFL.txt" ]]; then
    curl -fsSL "$BASE/$dir/OFL.txt" -o "$OUT/$dir/OFL.txt" || true
  fi
}

fetch inter "Inter%5Bopsz%2Cwght%5D.ttf"
fetch montserrat "Montserrat%5Bwght%5D.ttf"
fetch poppins "Poppins-Regular.ttf"
fetch poppins "Poppins-Bold.ttf"
fetch oswald "Oswald%5Bwght%5D.ttf"
fetch bebasneue "BebasNeue-Regular.ttf"
fetch anton "Anton-Regular.ttf"
fetch lobster "Lobster-Regular.ttf"
fetch pacifico "Pacifico-Regular.ttf"
fetch playfairdisplay "PlayfairDisplay%5Bwght%5D.ttf"
fetch dancingscript "DancingScript%5Bwght%5D.ttf"
fetch permanentmarker "PermanentMarker-Regular.ttf"
fetch notosans "NotoSans%5Bwdth%2Cwght%5D.ttf"

# Roboto is under apache/roboto
mkdir -p "$OUT/roboto"
curl -fsSL "https://raw.githubusercontent.com/google/fonts/main/apache/roboto/Roboto%5Bwdth%2Cwght%5D.ttf" -o "$OUT/roboto/Roboto.ttf" || true
curl -fsSL "https://raw.githubusercontent.com/google/fonts/main/apache/roboto/LICENSE.txt" -o "$OUT/roboto/LICENSE.txt" || true

echo "Fonts downloaded to $OUT"
