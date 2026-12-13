# 0004 – Navigation im MVP über ein eigenes Raster-Backend

- **Status:** angenommen
- **Datum:** 2026-12-09
- **Phase:** 0

## Kontext

Der Projektplan sieht in Phase 0 einen Spike vor, der Navmesh-Backends
(u. a. vleue_navigator, oxidized_navigation, eigenes recastnavigation-Binding)
vergleicht. Pflichtkriterium ist ein deterministischer Kachel-Neuaufbau. Das MVP
(Entscheidung 0003) nutzt nur rechtwinklige Graubox-Räume und verschiebt keine
Möbel zur Laufzeit.

## Entscheidung

- Für das MVP entsteht `city_nav_grid`: Raster-Navigation pro Raum
  (Rastermaß aus den RON-Grundrissen), A* mit deterministischem Tie-Break,
  Türen als Portale. Das ist die Rückfallebene des Projektplans
  („eigene Implementierung für rechtwinklige Räume“).
- `city_nav_grid` implementiert den Trait `NavBackend` aus `city_nav`.
  Simulation und Frontend kennen nur den Trait.
- Der Backend-Vergleich aus dem Phase-0-Spike folgt nach dem MVP, vor dem
  Platzierungsmodus (Phase 5).

## Alternativen

- **Spike jetzt durchführen:** bindet Zeit an eine Frage, die das MVP nicht stellt
  (Laufzeit-Neuaufbau nach Möbelverschiebung).
- **Externes Backend sofort übernehmen:** Abhängigkeit von Crates, die Bevy-Releases
  oft hinterherhinken (Risiko im Projektplan).

## Folgen

- Kein Laufzeit-Kachelneuaufbau im MVP.
- Schräge Wände oder Freiformflächen sind im MVP nicht möglich.
- `NavBuildInput` und `NavMeshData` müssen so allgemein bleiben, dass ein späteres
  Navmesh-Backend ohne Änderung der Simulation eingesetzt werden kann.
