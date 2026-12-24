#!/usr/bin/env bash
# Baut die Test-Figuren des Spikes aus den vier Quaternius-ZIPs nach out/.
#
# Aufruf: ./spikes/npc_animation/build.sh [ordner-mit-den-zips]   (sonst ~/Downloads)
# Voraussetzung: blender (getestet mit 5.2.1) und unzip im PATH.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ZIPS="${1:-$HOME/Downloads}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

for pattern in "Universal Animation Library\[*.zip" "Universal Animation Library 2\[*.zip" \
  "Ultimate Modular Men*.zip" "Ultimate Modular Women*.zip"; do
  zip="$(find "$ZIPS" -maxdepth 1 -name "$pattern" | sort | tail -n 1)"
  [[ -n "$zip" ]] || { echo "Nicht gefunden in $ZIPS: $pattern" >&2; exit 1; }
  unzip -qn "$zip" -d "$TMP"
done

one() { find "$TMP" -path "$1" | head -n 1; }

mkdir -p "$HERE/out"
blender -b --factory-startup --python-exit-code 1 -P "$HERE/retarget.py" -- "$HERE/out" \
  "$(one '*/UAL1_Standard.glb'),$(one '*/UAL2_Standard.glb')" \
  "man=$(one '*Modular Men*/glTF/Casual_2.gltf')" \
  "woman=$(one '*Modular Women*/glTF/Casual.gltf')"
