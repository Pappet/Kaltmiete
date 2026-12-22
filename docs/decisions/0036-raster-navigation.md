# 0036 – Raster-Navigation und Nav-Eingabe

- **Status:** vorgeschlagen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.2, Issue #117)
- **Bezug:** 0004 (Navigation hinter `NavBackend`), 0033 (Graubox-Geometrie),
  0035 (Objekt-Posen und Grundflächen), 0039 (Wegkosten); Entwurf M3: E11,
  E12

## Kontext

Ebene B der Navigation (Projektplan, Kapitel „Navigation“) ist bisher nur der
Trait `NavBackend` in `city_nav` (Notiz 0004): `build`, `rebuild_tile`,
`find_path`, `nearest_walkable`. Ab 3.4 laufen Bewohner in LOD 0 durch die
Räume; dafür braucht es ein Backend und eine Eingabe aus der Geometrie.

Randbedingungen: Die Grundrisse sind rechtwinklig (Rastermaß 0,5 m), Türen
sind 1,0 m breit, der Agentenradius ist 0,3 m (`NavSettings::default()`).
Möbel kommen aus 3.1b (Notiz 0035), Treppen sind gestapelte Podesttreppen
(Notiz 0033). Ergebnisse müssen deterministisch sein; der Trait bleibt
unverändert.

## Entscheidung

### Backend `city_nav_grid`

- Neue Sim-Crate ohne Bevy (`scripts/check-sim-deps.sh`), `backend = "grid"`,
  Format-Version 1. **Eine `NavMeshData` ist genau eine Kachel**; die
  Einstellungen stehen in mm im `payload`, `rebuild_tile` baut mit ihnen neu.
- Zellraster **0,1 m** aus `NavSettings.cell_size`, global an `div_euclid`
  ausgerichtet. **Abweichung von 0004** (dort Rastermaß der Grundrisse,
  0,5 m): Eine 1,0-m-Tür behielte mit 0,5-m-Zellen und 0,3 m Radius keine
  begehbare Zelle; mit 0,1 m sind es 4.
- Alle Indizes und Höhen aus ganzen mm (`i64`/`i128`), keine Gleitkommazahl
  im Ergebnis. Eine Zelle ist bedeckt, wenn ihre Mitte im geschlossenen
  Dreieck liegt; die höchste Fläche gewinnt; Neigung ≤ 45°.
- Hindernis: Zelle ohne Fläche oder die höhere Zelle einer Stufe über
  `max_step` zu einem bedeckten 8er-Nachbarn. Erosion mit einer Scheibe vom
  Radius des Agenten (45 Versätze, zeilenweise über Präfixsummen); Zellen
  außerhalb des Ausschnitts zählen als Hindernis.
- `payload` V1 als MessagePack-Array (`rmp-serde`), Zustände und Höhen als
  Binärblöcke; das Dekodieren prüft Backend, Version, Maße und Längen.
  Wertebereich |mm| ≤ 16 384 000 für Eingabe und Abfragen, höchstens
  4 000 000 Zellen je Kachel.
- `find_path`: A\* über 8 Nachbarn (Kosten 10/14, oktile Heuristik,
  Ecken-Regel, Tie-Break `(f, h, idx)`), danach Glättung vorwärts über eine
  Supercover-Sichtlinie (Amanatides–Woo, an exakten Ecken beide Seitenzellen)
  mit Stufen- und **eigener Höhentoleranz 50 mm**. Aufeinanderfolgende
  Rohpunkte werden nie geprüft (der A\*-Schritt ist schon gültig). Endpunkte
  tragen die Zellhöhe. 3.4 interpoliert `y` linear: gemessen höchstens 57 mm
  Abweichung von der Fläche, geschlossene Schranke ≈ 12 cm (Plan §6.3).
- `nearest_walkable`: Punkt selbst, wenn er begehbar ist; sonst Ringsuche
  um die ungeklemmte Zelle, 3D-Abstand in `i64`, Abbruch bei
  `(r·C − C/2)² > best`, Tie-Break `(d², idx)`.
- `AgentShape.radius` größer als der Bau-Radius → `None`; die Höhe wird in
  Version 1 nicht geprüft.

### Nav-Eingabe aus `city_graybox`

- `city_graybox` hat im MVP die Import-Rolle (Projektplan). `nav_input`
  liefert je Ort mit Rechteck eine Kachel (`TileId = PlaceId`) als
  Dreiecksliste und je Portal die Übergabepunkte (`NavPortal`). Ab 3.4 gehen
  sie als `NavGeometry` (Typ in `city_nav`) zusammen mit
  `Arc<dyn NavBackend>` in die Simulation; `city_sim` hängt nicht von
  `city_graybox` ab (E11).
- Fläche je Ort: Rechteck plus **Schwellen** in den Nachbarorten, abzüglich
  Wände und Füller (ohne Stürze), Möbel-Grundflächen und Treppen-Fußabdrücke;
  die Stücke aus `PlanRect::subtract` sind disjunkt. Im unteren Ort einer
  Treppe beide Rampen (dieselben wie `stair_ramps`) und das Podest.
- **Schwellen mit 0,5 m Vorzone** (`NAV_APRON_MM`), ab Wandfläche: Band
  ±(0,1 + 0,5) m um die Öffnung bzw. ±0,5 m um die 1,0 m breite
  Gehweg-Kante, geschnitten mit dem Rechteck des Nachbarn. **Abweichung vom
  Entwurf §1.8** („Öffnungsbreite × Wandstärke“): Ohne Vorzone fräße die
  Erosion die Türmitte von der Kachelkante her in beiden Kacheln weg. 0,5 m
  liegen in der Türvorzone (0,9 m), die Regel 10 freihält.
- **Treppe oben als festes Stück:** Gestapelte Treppen haben keinen Punkt
  gleicher Höhe, der in beiden Kacheln begehbar ist (über der Innenbahn liegt
  der nächste Lauf 2). Die Punkte je Treppe:

  | Punkt | Kachel | Lage (`u` = Antrittskante) | Höhe |
  | --- | --- | --- | --- |
  | Antritt | unten | Mitte Wandlauf, u − 0,45 m | e |
  | Lauf 2 oben | unten | Mitte Innenlauf, u + 0,6 m (`NAV_STAIR_FLIGHT_MM`) | e + 2636 |
  | Lochkante | keine (`tile: None`) | Mitte Innenlauf, u | e + 3000 |
  | Austritt | oben | Mitte Innenlauf, u − 0,45 m | e + 3000 |

  Das Stück Lauf 2 oben → Lochkante → Austritt (1,05 m) kommt nicht aus
  `find_path`; 3.4 hängt es zwischen die beiden Kachelwege.
- **Feste Stücke außerhalb von `find_path`:** das Treppenstück und das
  Endstück Zugangspunkt → Slot. 3.4 prüft sie getrennt (gegen `stair_ramps`
  bzw. die Slot-Pose). Standpunkte gehen vor `find_path` immer durch
  `nearest_walkable`.
- **Invariante:** Jede Zelle, die Regel 5 als begehbar wertet, ist auch im
  Nav-Raster begehbar, und jede Kante zwischen zwei solchen Zellen ist ein
  erlaubter Schritt (`placement/nav_superset.rs`, mini mit Möbeln und
  Zufallsräume). Meldet der Validator nichts, gibt es die Wege.

### Vorläufig, bis Peter bestätigt (Plan §17)

Umgesetzt ist jeweils die empfohlene Variante; ein Umschwenken ändert nur die
genannte Stelle.

- **P1 Haltestellendach:** (a) jede Möbel-Grundfläche ist ein Hindernis,
  auch das Dach, gleich den Kollidern aus 3.1b. Stelle: `nav::blocks_nav`.
  Für (b) gäbe sie für `tram_stop` `false` zurück; die Invariante gälte für
  diesen Typ dann nur in eine Richtung.
- **P2 Slot-Ziel der Abnahme 1:** (a) der erste Zugangspunkt in
  `access_mm`-Reihenfolge, der begehbar ist und von allen Portalpunkten der
  Kachel erreicht wird (wie Regel 5). Stelle: `SLOT_POINT_FIRST` in
  `city_nav_grid/tests/mini_nav.rs`. Auch 3.4 nimmt diese Regel, vom
  Eintrittspunkt der Kachel aus.
- **P3 Treppenhäuser ohne Hoftür:** (a) Weg von jeder Tür bzw. (Keller) vom
  Antritt zu einem Prüfpunkt mindestens 0,5 m hinter dem Fußabdruck, in allen
  zehn Orten mit Treppe, dazu die Gangzeile in der Mitte des Fußabdrucks.
  Wörtlich (Haustür → Hoftür) nur in `a_stairs_0` und `b_stairs_0`, in
  `c_stairs_0` Haustür → Wohnungstüren. Stellen: `STAIR_CHECK_BEHIND_MM`,
  `CHECK_ALL_STAIRWELLS`.

### Messwerte (`mini`, Release, `tests/mini_nav_perf.rs`)

| Größe | Wert | Plan (obere Grenze) |
| --- | --- | --- |
| Kacheln | 75 | 75 |
| Zellen gesamt | 437 355 | ≤ 437 355 |
| bedeckt / begehbar ohne Möbel | 370 164 / 297 925 | ≈ 371 000 / ≈ 299 000 |
| bedeckt / begehbar mit Möbeln | 351 599 / 276 619 | – |
| `payload` gesamt | 2 188 596 B | ≤ 2,2 MB |
| größte Kachel | `a_cellar` 23 364 Zellen, 116 846 B | 23 364, ≤ 117 kB |
| Bau aller Kacheln (Minimum aus 5) | 9–15 ms | < 50 ms |
| Dekodieren der größten Kachel | 0,04–0,07 ms | – |

## Alternativen

- **`NavBuildInput` um Rechtecke erweitern:** einfacher zu rastern, verengt
  aber die Vertragsform (0004, Entwurf §1.8).
- **Mehrere Kacheln in einer `NavMeshData`:** Die Kachel müsste aus dem
  Punkt geraten werden; an Schwellen liegt ein Punkt in zwei Kacheln.
- **Mehrlagiges Höhenfeld** (Spannen je Zelle): gäbe einen gemeinsamen Punkt
  am oberen Treppenende, kostet aber A\*, Erosion und Format; erst mit einem
  allgemeinen Import.
- **Eigene Kachel je Treppe:** gemeinsame Punkte ohne festes Stück, aber
  `TileId ≠ PlaceId` gegen das Issue.
- **Schwellen nur in Wandstärke:** Die Türmitte wäre in keiner Kachel
  begehbar.
- **Erosion mit Quadrat wie Regel 5:** strenger; die Scheibe ist näher am
  Kapselradius und hält die Invariante.
- **Schnitte geschlossen statt Stücke geschlossen:** bricht die Invariante
  (im Modell 138 von 2 981 Fällen).
- **Naive Erosion:** etwa fünfmal teurer; sie bleibt als Referenz im Test.
- **Glättungstoleranz `max_step` (250 mm):** Die Glättung hätte den Knick
  Boden → Lauf überspringen können (bis 259 mm Abweichung).

## Folgen

- 3.4 nutzt `NavPortal.points` und hängt das Treppenstück zwischen zwei
  Kachelwege; das Slot-Endstück kommt dazu.
- Validator ohne Befunde ⇒ Wege vorhanden (Invariante oben).
- Kein Neuaufbau zur Laufzeit im MVP; `rebuild_tile` ist nur getestet.
- Keine Änderung der Simulation: Die Determinismus-Hashes bleiben gleich.
- `city_graybox` und `city_nav_grid` hängen nur als Dev-Abhängigkeit
  voneinander ab (Invariantentest bzw. Abnahmetests).
- Später prüfen: Dekodieren je `find_path` (Cache in 3.4?), mehrlagige
  Zellen für den Blender-Import, Kopfhöhe (`agent_height`) ab Version 2,
  P1 neu mit dem genaueren Kollider aus 3.7.
