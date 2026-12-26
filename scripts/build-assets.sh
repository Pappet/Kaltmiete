#!/usr/bin/env bash
# Baut alle prozeduralen Basic-Assets aus `assets/sources/**/*.sculta`
# mit Sculta (ehemals Forma) als strikte, wasserdichte glTF-2.0-GLBs nach `assets/`.
#
# Aufruf:
#   ./scripts/build-assets.sh                  # erzeugt alle .glb-Dateien
#   ./scripts/build-assets.sh --render /tmp/p  # erzeugt zusätzlich 4-Ansichten-PNGs
#
# Danach folgen die Figuren (`build-figures.sh`), falls Blender und die Pakete da sind.
#
# Die Sculta-Version ist fest: Nur mit ihr sind die GLBs bitgleich
# reproduzierbar. Ein natives `sculta` im PATH wird nur in genau dieser
# Version benutzt, sonst lädt `npx` die gepinnte npm-Version.
set -euo pipefail

SCULTA_VERSION="0.4.7"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_ROOT="$ROOT/assets/sources"
OUT_ROOT="$ROOT/assets"
RENDER_DIR=""

usage() {
  echo "Aufruf: $0 [--render <verzeichnis>]" >&2
  exit 2
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --render)
      [[ $# -ge 2 && -n "$2" ]] || usage
      RENDER_DIR="$2"
      shift 2
      ;;
    -h | --help)
      usage
      ;;
    *)
      echo "Unbekanntes Argument: $1" >&2
      usage
      ;;
  esac
done

if [[ -n "$RENDER_DIR" ]]; then
  mkdir -p "$RENDER_DIR"
fi

if command -v sculta >/dev/null 2>&1 &&
  [[ "$(sculta --version 2>/dev/null)" == "sculta $SCULTA_VERSION"* ]]; then
  SCULTA=(sculta)
else
  if command -v sculta >/dev/null 2>&1; then
    echo "Hinweis: $(command -v sculta) ist nicht Version $SCULTA_VERSION, nutze npx." >&2
  fi
  SCULTA=(npx -y "sculta-3d@$SCULTA_VERSION")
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
  # Der Teile-Bericht ist lang; gezeigt werden nur Warnungen, bei einem Fehler
  # der ganze Bericht.
  if ! report="$("${SCULTA[@]}" "${args[@]}" 2>&1)"; then
    echo "$report" >&2
    echo "Fehler beim Bauen von $rel" >&2
    exit 1
  fi
  grep -i 'warn' <<<"$report" >&2 || true
  count=$((count + 1))
done < <(find "$SRC_ROOT" -type f -name '*.sculta' -print0 | sort -z)

echo "Fertig: $count GLB-Assets mit Sculta $SCULTA_VERSION erzeugt."

# Die Figuren brauchen Blender und die Pakete von Quaternius. Fehlt etwas davon
# (Ende mit 3), nennt das Skript es in einer Zeile, und die Props genügen.
status=0
"$ROOT/scripts/build-figures.sh" || status=$?
[[ $status -eq 3 ]] || exit "$status"
