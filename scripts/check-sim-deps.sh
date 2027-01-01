#!/usr/bin/env bash
# Abhängigkeitsregel aus dem Projektplan: city_sim und alles darunter dürfen
# nie von der Bevy-Gesamt-Crate, bevy_render, egui oder einer Fenster-
# bzw. Grafik-Bibliothek abhängen.
#
# Profiling (Issue #42): Ohne Feature zieht keine dieser Crates `tracing`
# oder Tracy (kein Abhängigkeits-Overhead). Mit `city_sim --features trace`
# gilt dieselbe Verbotsliste; `tracing` ist dann erlaubt, Tracy weiterhin
# nicht (die Tracy-Anbindung gehört allein zu `city_headless --features tracy`).
set -euo pipefail

FORBIDDEN='^(bevy|bevy_render|bevy_winit|bevy_window|bevy_pbr|bevy_asset|egui|eframe|winit|wgpu|avian3d) v'
NO_TRACING='^(tracing|tracing-[a-z-]+|tracy-[a-z-]+) v'
NO_TRACY='^(tracing-tracy|tracy-[a-z-]+) v'
CRATES=(city_core city_content city_nav city_graybox city_nav_grid city_sim city_run city_scene city_save)

status=0

# check <Beschreibung> <Muster> <cargo-tree-Argumente...>
check() {
    local label=$1 pattern=$2
    shift 2
    local tree hits
    # Fehler von `cargo tree` (z. B. unbekanntes Feature) dürfen nicht als
    # „keine Treffer“ durchgehen.
    if ! tree=$(cargo tree "$@" -e normal,build --prefix none 2>&1); then
        echo "FEHLER: cargo tree für $label fehlgeschlagen:"
        echo "$tree" | sed 's/^/  /'
        status=1
        return
    fi
    hits=$(echo "$tree" | grep -E "$pattern" | sort -u || true)
    if [[ -n "$hits" ]]; then
        echo "FEHLER: $label hängt von verbotenen Crates ab:"
        echo "$hits" | sed 's/^/  - /'
        status=1
    else
        echo "ok: $label"
    fi
}

for crate in "${CRATES[@]}"; do
    check "$crate" "$FORBIDDEN|$NO_TRACING" -p "$crate"
done
check "city_sim --features trace" "$FORBIDDEN|$NO_TRACY" -p city_sim --features trace

exit $status
