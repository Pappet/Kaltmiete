#!/usr/bin/env bash
# Abhängigkeitsregel aus dem Projektplan: city_sim und alles darunter dürfen
# nie von der Bevy-Gesamt-Crate, bevy_render, egui oder einer Fenster-
# bzw. Grafik-Bibliothek abhängen.
set -euo pipefail

FORBIDDEN='^(bevy|bevy_render|bevy_winit|bevy_window|bevy_pbr|bevy_asset|egui|eframe|winit|wgpu|avian3d) v'
CRATES=(city_core city_content city_nav city_sim city_save)

status=0
for crate in "${CRATES[@]}"; do
    hits=$(cargo tree -p "$crate" -e normal,build --prefix none 2>/dev/null \
        | grep -E "$FORBIDDEN" | sort -u || true)
    if [[ -n "$hits" ]]; then
        echo "FEHLER: $crate hängt von verbotenen Crates ab:"
        echo "$hits" | sed 's/^/  - /'
        status=1
    else
        echo "ok: $crate"
    fi
done
exit $status
