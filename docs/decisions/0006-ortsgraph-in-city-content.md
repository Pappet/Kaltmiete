# 0006 – Aufbau des Ortsgraphen in `city_content`

- **Status:** vorgeschlagen
- **Datum:** 2026-12-13
- **Phase:** 1 (M1)

## Kontext

In M1 Aufgabe 1.1 (#4) wird die Orts-Hierarchie (`DistrictDef`) als RON-Schema
in `city_content` geladen, validiert (inklusive Erreichbarkeit jedes Raums von
der Straße) und in einen `PlaceGraph` aus `city_nav` überführt. Die ursprüngliche
Crate-Tabelle in `docs/projektplan.md` sah für `city_content` nur `city_core`
als Abhängigkeit vor.

## Entscheidung

- `city_content` darf von `city_nav` abhängen (`city_content → city_nav → city_core`).
- `DistrictLayout` in `city_content` validiert das Viertel, vergibt die
  `PlaceId`s und baut direkt den `PlaceGraph` inklusive Wegkosten und
  Zugangsregeln auf.
- Die Crate-Tabelle in `docs/projektplan.md` wird entsprechend ergänzt.

## Alternativen

- **Ortsgraph erst in `city_sim` bauen:** Dupliziert die Erreichbarkeitsprüfung
  (eigene BFS in `city_content`, zweiter Graph-Aufbau in `city_sim`) und
  erschwert Wegzeit-Tests für reine Content-Aufgaben wie das Mini-Viertel (#5).
- **`city_nav` von `city_content` abhängen lassen:** Zieht `ron` und alle
  Content-Schemas in `city_nav` und damit in künftige `city_nav_<backend>`-Adapter.

## Folgen

- `city_nav` hängt selbst nur von `city_core`, `serde` und `thiserror` ab; der
  Abhängigkeits-Check (`scripts/check-sim-deps.sh`) bleibt vollständig grün und
  frei von Bevy, Render- oder GUI-Crates.
- `city_editor` zieht transitiv `city_nav` mit (reines Rust, vernachlässigbarer
  Build-Aufwand), kann dadurch aber künftig auch Wegzeiten und Erreichbarkeit
  direkt prüfen.
- *Nachtrag (#115, Notiz 0039):* Die Kantenkosten bleiben Mittelpunkt →
  Portal → Mittelpunkt. Damit sie zur gelaufenen Strecke passen, sind lange
  Außenzonen in Abschnitte von höchstens 22 m geteilt, und Treppenkanten
  zahlen die Lauflänge der Podesttreppe (`stairs_path_meters`) statt der
  Stockwerkshöhe.
