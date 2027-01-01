# 0010 – Möblierung und Belegung im Viertel-Format

- **Status:** angenommen
- **Datum:** 2026-12-14
- **Phase:** 1 (M1, Aufgabe 1.2, Issue #5)
- **Ergänzt durch:** 0026 (Werkzeug und Ersatzteile im Kiosk), 0027 (Objekte der
  Tafel, Startwerte je Wohnung), 0028 (Startzustand je Objekt), 0035 (Pose im Raum),
  0046 (`workplace_place` als Treffpunkt einer Rolle)

## Kontext

Das Mini-Viertel (`content/districts/mini.ron`) braucht mehr als den
Ortsgraphen aus Notiz 0006:

- welche Smart Objects in welchem Raum stehen (Betten, Herd, Theke, Ofen,
  Arbeitsplätze in der Außenwelt, Haltestelle);
- wer in welcher Wohnung wohnt: Haushalt mit Rollen, Spieler oder leer.

1.10 (#13) soll daraus Bewohner und Möbel erzeugen. Leitprinzip 3 verlangt,
dass neue Viertel keinen neuen Rust-Code brauchen.

## Entscheidung

- **Möblierung am Ort:** `RoomDef`, `OutdoorZoneDef` und `AbstractPlaceDef`
  bekommen `objects: [PlacedObjectDef(id, object_type)]`. Das Feld ist
  optional (`#[serde(default)]`), bestehende Viertel bleiben gültig.
  - `DistrictLayout::placed_objects()` liefert die Objekte nach ID sortiert,
    jeweils mit der `PlaceId` ihres Ortes.
  - Objekt-IDs sind im Viertel eindeutig (`DuplicateId { kind: "object" }`).
  - Die Position im Raum folgt erst mit der Darstellung (Phase 2a); bis dahin
    zählt nur der Ort.
- **Belegung an der Wohnung:** `UnitDef` bekommt `occupancy:
  Option<Occupancy>` mit `Vacant`, `Player` und `Household(members: [Rollen-ID])`.
  - Nur Einheiten der Art `Apartment` dürfen eine Belegung haben.
  - Ein Haushalt hat mindestens ein Mitglied.
  - Namen, Alter und Beziehungen erzeugt 1.10 deterministisch aus Seed und
    Wohnung. Das Viertel legt nur fest, welche Rollen dort wohnen.
- **Querverweise prüft die Registry:** Objekttypen der Möblierung und Rollen
  der Haushalte müssen existieren, sobald Objekte bzw. Rollen geladen sind
  (`Registry::validate`). `DistrictLayout::compile` kennt weder Objekte noch
  Rollen und prüft nur, was das Viertel allein entscheiden kann.
- **Wer arbeitet wo:** Den Arbeitsort einer Rolle findet 1.10 über die Raumart
  (`workplace_kind`: bakery, kiosk, outside_world). Im Mini-Viertel gibt es je
  Art genau einen Raum; ein Test sichert das ab. Ein expliziter Arbeitsort pro
  Bewohner ist erst nötig, wenn es mehrere Betriebe derselben Art gibt.

## Alternativen

- **Möblierung in einer eigenen Datei je Viertel:** Das trennt Raum und
  Inhalt, dafür muss jede ID doppelt gepflegt werden, und ein umbenannter Raum
  bricht still. Verworfen.
- **Bewohner vollständig im Viertel beschreiben** (Name, Alter, Beziehungen):
  Das macht die Datei lang und nimmt der Generierung in 1.10 den Spielraum.
  Verworfen; die Rollen reichen für die Abnahme von 1.2.
- **Belegung als eigene Liste neben den Gebäuden:** Die Zuordnung zur Wohnung
  würde dann über die ID laufen. Direkt an der Wohnung ist sie leichter zu
  lesen und kann keine unbekannte Wohnung nennen.

## Folgen

- 1.10 erzeugt Möbel und Bewohner direkt aus der Registry. Wie aus den
  String-IDs stabile `ObjectId`s, `HouseholdId`s und `AgentId`s werden, regelt
  Notiz 0011.
- Abweichungen vom Umsetzungsplan 1.2:
  - Der Kiosk hat noch keine Objekte für Werkzeug und Ersatzteile. Die kommen
    mit dem Handel in M2.
  - Tafel und Maklerbüro sind Räume ohne eigene Objekttypen. Ihre Interaktionen
    folgen mit den Meilensteinen, die sie brauchen.
  - Bäckerei und Kiosk stehen in eigenen Gebäuden südlich der Straße.
- Eine Beobachtung aus dem Sim-Test: Wer vor dem Ende seines harten
  Schlafblocks schlafen geht, schläft 7–8 h am Stück, auch über den
  Schichtbeginn hinaus. Messwerte im bevölkerten Viertel stehen in Notiz 0011;
  gelöst mit dem Wecker aus Notiz 0012 (#30).
