#!/usr/bin/env bash
# Baut alle prozeduralen Basic-Assets aus `assets/sources/**/*.sculta`
# mit Sculta (ehemals Forma) als strikte, wasserdichte glTF-2.0-GLBs nach `assets/`.
#
# Aufruf:
#   ./scripts/build-assets.sh                  # erzeugt alle .glb-Dateien
#   ./scripts/build-assets.sh --render /tmp/p  # erzeugt zusätzlich 4-Ansichten-PNGs
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_ROOT="$ROOT/assets/sources"
OUT_ROOT="$ROOT/assets"
RENDER_DIR=""

if [[ "${1:-}" == "--render" ]]; then
  RENDER_DIR="${2:?Pfad für --render fehlt}"
  mkdir -p "$RENDER_DIR"
fi

if command -v sculta >/dev/null 2>&1; then
  SCULTA=(sculta)
else
  SCULTA=(npx -y sculta-3d)
fi

count=0
while IFS= read -r -d '' src; do
  rel="${src#"$SRC_ROOT/"}"
  out="$OUT_ROOT/${rel%.sculta}.glb"
  mkdir -p "$(dirname "$out")"

  args=(eval --strict --scene --out "$out")
  if [[ -n "$RENDER_DIR" ]]; then
    png="$RENDER_DIR/$(basename "${rel%.sculta}").png"
    args+=(--render "$png" --size 768)
  fi
  args+=("$src")

  echo "Baue ${rel%.sculta}.glb ..."
  "${SCULTA[@]}" "${args[@]}" >/dev/null
  count=$((count + 1))
done < <(find "$SRC_ROOT" -type f -name '*.sculta' -print0 | sort -z)

echo "Fertig: $count GLB-Assets erzeugt."
