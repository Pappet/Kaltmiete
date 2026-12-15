#!/usr/bin/env bash
# Abhängigkeitsregel aus dem Projektplan: city_sim und alles darunter dürfen
# nie von der Bevy-Gesamt-Crate, bevy_render, egui oder einer Fenster-
# bzw. Grafik-Bibliothek abhängen.
set -euo pipefail

FORBIDDEN='^(bevy|bevy_render|bevy_winit|bevy_window|bevy_pbr|bevy_asset|egui|eframe|winit|wgpu|avian3d) v'
CRATES=(city_core city_content city_nav city_sim city_save)

# Zusätzlich mit Profiling-Feature (Issue #42): `trace` darf nur `tracing`
# und `bevy_ecs/trace` hinzunehmen.
CHECKS=("${CRATES[@]}" "city_sim --features trace")

status=0
for check in "${CHECKS[@]}"; do
    # shellcheck disable=SC2086 # Feature-Argumente gewollt aufgeteilt
    hits=$(cargo tree -p $check -e normal,build --prefix none 2>/dev/null \
        | grep -E "$FORBIDDEN" | sort -u || true)
    if [[ -n "$hits" ]]; then
        echo "FEHLER: $check hängt von verbotenen Crates ab:"
        echo "$hits" | sed 's/^/  - /'
        status=1
    else
        echo "ok: $check"
    fi
done
exit $status
