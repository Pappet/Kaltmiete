# Kaltmiete

Lebenssimulation eines dichten, vollständig begehbaren Stadtviertels mit 150
bis 300 Bewohnern in Rust und Bevy. Der Spieler arbeitet sich vom mittellosen
Mieter zum Vermieter mehrerer Häuser hoch. **Die Simulation ist das Produkt;
die First-Person-Darstellung ist ihr Fenster.**

> Projekt und Repository heißen „Kaltmiete“; das Crate-Präfix bleibt `city_`
> (siehe `docs/decisions/0001`).

Der vollständige Plan liegt in [`docs/projektplan.md`](docs/projektplan.md).

## Stand

**Phase 0 – Fundament und Spikes.** Der Weg zum MVP steht in
[`docs/umsetzungsplan-mvp.md`](docs/umsetzungsplan-mvp.md). Der Workspace mit allen Crates steht als
Gerüst, CI ist eingerichtet. Offen sind die Spikes (siehe [`spikes/`](spikes/README.md)).

## Aufbau

```
crates/
  city_core          IDs, SimTime, Kalender, Bedingungen, Effekte
  city_content       RON-Definitionen laden, Registry, Validierung
  city_nav           Ortsgraph, Wegesuche, Trait NavBackend
  city_sim           Simulation mit bevy_ecs – headless, deterministisch
  city_save          Speicherstände (MessagePack + zstd), Replays
  city_physics       Adapter für Avian 3D
  city_tools_common  SPECTRUM-Look für die egui-Tools
  city_import        Blender-glTF-Import            (Programm)
  city_view          Bevy-Frontend, First-Person    (Programm)
  city_headless      Szenario-Runner, Determinismus (Programm)
  city_monitor       Viertel-Monitor                (Programm)
  city_editor        Content-Editor                 (Programm)
  city_planner       Viertelplaner                  (Programm)
content/             RON-Inhalte (nur über city_content gelesen)
assets/              glTF, Texturen, Audio (Git LFS)
docs/                Projektplan, Kompatibilitätsmatrix, Entscheidungen
spikes/              Phase-0-Prototypen
```

**Abhängigkeitsregel:** `city_sim` und alles darunter hängen nie von `bevy`
(Gesamt-Crate), `bevy_render`, `egui` oder einer Fenster-Bibliothek ab.
`scripts/check-sim-deps.sh` prüft das in CI.

## Loslegen

Voraussetzungen: Rust stable (≥ 1.97.1). Unter Linux zusätzlich
`pkg-config libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev`.

```bash
cargo test --workspace                       # alle Tests
cargo run -p city_headless -- --days 7       # Mini-Viertel 7 Spieltage headless, Hash pro Tag
cargo run -p city_headless -- --check-determinism --days 3
cargo run -p city_monitor                    # Viertel-Monitor mit eingebetteter Simulation
cargo run -p city_view                       # 3D-Testszene (Gehweg + Theke)
cargo bench -p city_sim                      # Schedule-Overhead und Ereignissprung
./scripts/check-sim-deps.sh                  # Abhängigkeitsregel prüfen
```

Programme aus dem Repository-Wurzelverzeichnis starten, damit `content/`
gefunden wird.

## Arbeitsweise

1. Zu Beginn jeder Phase: Aufgabenliste mit kleinen, einzeln testbaren Aufgaben.
2. Jede Aufgabe endet mit grünen Tests in CI.
3. Architekturentscheidungen als kurze Notiz in `docs/decisions/`.
4. Am Ende jeder Phase: Gate-Prüfung, Profiling, `docs/compat.md` und Plan aktualisieren.
