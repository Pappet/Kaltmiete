#!/usr/bin/env bash
# Baut die Figuren und Clips der Ansicht aus vier Quaternius-Paketen (CC0)
# nach assets/figures/. Beschreibung: assets/README.md, Abschnitt „Figuren“.
#
# Aufruf: ./scripts/build-figures.sh [ordner-mit-den-zips]   (sonst ~/Downloads)
#
# Voraussetzung: unzip und Blender 5.2.1 (`blender` im PATH oder BLENDER=/pfad).
# Gelaufen ist der Bau mit 5.1.2, 5.2.1 und 5.3.1; älteres als 5.1 lehnt das Skript ab.
# Statt des Programms geht das Python-Paket: BPY_PYTHON=/pfad/zu/python, in dem
# `pip install bpy==5.2.1` lief.
#
# Ende mit 0: gebaut. 1: Bau gescheitert, assets/figures/ bleibt wie es war.
# 3: Blender, unzip oder ein Paket fehlt oder Blender ist zu alt, nichts getan.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/assets/figures"

if [[ $# -gt 1 || "${1:-}" == -* ]]; then
  echo "Aufruf: $0 [ordner-mit-den-zips]" >&2
  exit 2
fi
ZIPS="${1:-${HOME:-}/Downloads}"

missing=()
version=""
if [[ -n "${BPY_PYTHON:-}" ]]; then
  version="$("$BPY_PYTHON" -c 'import bpy; print("Blender", bpy.app.version_string)' 2>/dev/null)" ||
    missing+=("Python mit bpy (BPY_PYTHON=$BPY_PYTHON)")
  RUN=("$BPY_PYTHON")
else
  BLENDER="${BLENDER:-blender}"
  if command -v "$BLENDER" >/dev/null 2>&1; then
    version="$("$BLENDER" --version 2>/dev/null)" || missing+=("ein lauffähiges Blender ($BLENDER)")
  else
    missing+=("Blender ($BLENDER)")
  fi
  RUN=("$BLENDER" -b --factory-startup --python-exit-code 1 -P)
fi
if [[ "$version" =~ Blender\ ([0-9]+)\.([0-9]+)[^[:space:]]* ]]; then
  version="${BASH_REMATCH[0]}"
  if ((BASH_REMATCH[1] < 5 || (BASH_REMATCH[1] == 5 && BASH_REMATCH[2] < 1))); then
    missing+=("Blender 5.2.1 (gefunden: $version)")
  fi
else
  version=""
fi
command -v unzip >/dev/null 2>&1 || missing+=("unzip")

# Reihenfolge wie im Aufruf von build.py.
PATTERNS=("Universal Animation Library\[*.zip" "Universal Animation Library 2\[*.zip"
  "Ultimate Modular Men*.zip" "Ultimate Modular Women*.zip")
FOUND=()
for pattern in "${PATTERNS[@]}"; do
  zip=""
  if [[ -d "$ZIPS" ]]; then
    zip="$(find -L "$ZIPS/" -maxdepth 1 -type f -name "$pattern" | sort | tail -n 1)"
  fi
  if [[ -n "$zip" ]]; then
    FOUND+=("$zip")
  else
    missing+=("${pattern//\\/} in $ZIPS")
  fi
done

if [[ ${#missing[@]} -gt 0 ]]; then
  list="$(printf ', %s' "${missing[@]}")"
  echo "Figuren nicht gebaut, es fehlt: ${list:2}. Anleitung: assets/README.md" >&2
  exit 3
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/out"
FOLDERS=()
for i in "${!FOUND[@]}"; do
  mkdir "$TMP/$i"
  FOLDERS+=("$TMP/$i")
  if ! unzip -qn "${FOUND[$i]}" -d "$TMP/$i"; then
    echo "Nicht entpackbar: ${FOUND[$i]}" >&2
    exit 1
  fi
done

echo "Baue Figuren und Clips, das dauert einige Minuten ..."
status=0
"${RUN[@]}" "$ROOT/scripts/figures/build.py" -- "$TMP/out" "${FOLDERS[@]}" >"$TMP/log" 2>&1 || status=$?

if [[ ! -s "$TMP/out/masse.txt" ]]; then
  cat "$TMP/log" >&2
  echo "Fehler: ${version:-Blender} brach ohne Bericht ab, gebraucht wird Blender 5.2.1. assets/figures/ ist unverändert." >&2
  exit 1
fi
cat "$TMP/out/masse.txt"
if [[ $status -ne 0 ]]; then
  # Nur wenn ein Fehler nicht vorgesehen war, hilft die Ausgabe von Blender.
  if grep -q '^Traceback' "$TMP/log"; then
    cat "$TMP/log" >&2
  fi
  echo "Fehler: siehe Bericht. assets/figures/ ist unverändert." >&2
  exit 1
fi

mkdir -p "$OUT"
if [[ -f "$OUT/masse.txt" ]]; then
  if changes="$(diff "$OUT/masse.txt" "$TMP/out/masse.txt")"; then
    verdict="Maße wie beim vorigen Bau."
  else
    verdict="Maße anders als beim vorigen Bau (< vorher, > jetzt):"$'\n'"$changes"
  fi
else
  verdict="Erster Bau, noch kein Vergleich der Maße."
fi
cp "$TMP/out/"*.glb "$TMP/out/masse.txt" "$OUT/"
count="$(find "$TMP/out" -name '*.glb' | wc -l)"
echo
echo "$verdict"
echo "Fertig: $((count)) GLBs nach assets/figures/ geschrieben."
