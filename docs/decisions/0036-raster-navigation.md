# 0036 – Raster-Navigation und Nav-Eingabe

- **Status:** angenommen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.2, Issue #117)
- **Bezug:** 0004 (Navigation hinter `NavBackend`), 0033 (Graubox-Geometrie),
  0035 (Objekt-Posen und Grundflächen), 0039 (Wegkosten); Entwurf M3: E11,
  E12
- **Ergänzt durch:** 0037 (Bewegung in LOD 0), 0075 (Kulisse im Weg sperrt auch), 0081
  (`city_sim` nutzt `city_graybox` doch)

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
  tragen die Zellhöhe, liegen auf einem Treppenlauf also bis S·C/2 ≈ 30 mm
  neben der Rampe (S = Steigung 1500/2475): „Lauf 2 oben“ kommt als e + 2606
  zurück (Zellmitte), der Portalpunkt liegt bei e + 2636. Start und Ziel in
  derselben Zelle ergeben zwei Punkte `[from′, to′]`, auch wenn sie gleich
  sind; 3.4 muss Teilstücke der Länge 0 vertragen.
- Höhe zwischen den Punkten: 3.4 interpoliert `y` linear. Gemessen (1 500
  Zufallsstrecken im Modell, auf `mini` nachgeprüft) weicht die Gerade
  höchstens 57 mm von der Fläche ab (Knick Podest → Lauf). Geschlossene
  Schranke ≈ 12 cm: Längs der Strecke liegt alle ≤ 50 mm eine geprüfte
  Zellmitte, die Abweichung ändert sich dazwischen höchstens mit S, also
  ≤ 50 mm + S·C/2 ≈ 80 mm; bei schrägen Strecken kommt der Rasterfehler der
  Zellmitten dazu, ≤ (C/2)·(1 + √2)/2·S ≈ 37 mm. Mit der Toleranz
  `max_step` (250 mm) wären es bis 259 mm.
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
  *Nachtrag:* Seit Notiz 0081 doch, aber nur für die Flächen zum Ablegen. Die
  Navigation kommt weiter über `NavGeometry` herein.
- Fläche je Ort: Rechteck plus **Schwellen** in den Nachbarorten, abzüglich
  Wände und Füller (ohne Stürze), Möbel-Grundflächen und Treppen-Fußabdrücke;
  die Stücke aus `PlanRect::subtract` sind disjunkt. Im unteren Ort einer
  Treppe beide Rampen (dieselben wie `stair_ramps`) und das Podest, jeweils nur
  bis an die Wände um die Treppe (Notiz 0033). Unter den Wänden bleibt das Netz
  leer. Sie liegen auf dem Zellraster und enthalten so in jeder Zelle die Mitte.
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
  Nav-Raster begehbar, und jede 4er-Kante zwischen zwei solchen Zellen ist
  ein erlaubter Schritt (`placement/nav_superset.rs`, mini mit Möbeln und
  Zufallsräume). Meldet der Validator nichts, gibt es die Wege.
  **Voraussetzungen** (so auch im Test): Radius ein Vielfaches der Zelle
  (300 = 3 × 100), Innenflächen auf dem Zellraster (beide Raster haben dann
  dieselben Zellmitten, das Quadrat ±R von Regel 5 ist strenger als die
  Scheibe); ausgenommen sind die Treppen-Fußabdrücke (dort tragen die
  möbelfreie Treppenzone aus Regel 10 und `stairwells_pass_the_stair`) und
  Möbel mit Rückfall-Pose (`PoseSource::Fallback`, in `mini` keine). Die
  Invariante hängt an der Schnittregel: Boden-Stücke werden geschlossen
  gerastert, eine Zellmitte auf einer Möbelkante zählt als bedeckt.

### Grenzen

- **Restabstand kleiner als R:** Erodiert wird gegen ganze Hinderniszellen.
  Ein Möbel darf bis an die Mitte einer freien Nachbarzelle reichen, und
  Wegpunkte liegen irgendwo in einer begehbaren Zelle. Untergrenze des
  Abstands Weg ↔ Hindernis daher ≈ 0,25 m achsparallel und ≈ 0,21 m an
  einer Möbelecke (Fixture im Review: 214 mm); gemessen auf `mini` 0,26 m
  an Wegpunkten (Stand #139, 10-mm-Abtastung), 0,30 m an Zellmitten. Das
  liegt unter dem Kapselradius der Ansicht (0,28 m, `city_view::agents`).
  **Festgelegt (Peter, 2026-12-22):** Der Kontakt wird hingenommen, der
  Bau-Radius bleibt 0,3 m (in der 1,0-m-Tür 4 Zellen; ein größerer kostete
  Türzellen).
- **Hindernisse schmaler als eine Zelle:** Ein Schnitt, der keine Zellmitte
  echt enthält (eine Seite ≤ 0,1 m, je nach Lage), leert keine Zelle und
  verschwindet aus dem Raster. Regel 5 sperrt dagegen das um R vergrößerte
  Rechteck und sieht solche Möbel; die Invariante bleibt (das Nav-Raster
  ist dann großzügiger), aber Agenten liefen hindurch. **Festgelegt (Peter,
  2026-12-22):** Jede Grundflächenseite ist größer als 0,1 m. Die Ladeprüfung
  lehnt schmalere ab (`MIN_FOOTPRINT_SIDE_MM`, gerechnet in ganzen mm, Issue
  #140); ab 101 mm enthält jede Lage echt eine Zellmitte. In `mini` ist die
  kleinste Seite 0,14 m (Heizkörper); der Test
  `every_blocking_furniture_box_clears_a_cell` prüft weiter die Folge am
  Raster. Eine Kachel ganz ohne bedeckte Zelle ist ein
  Baufehler.
- **Stufenregel asymmetrisch:** Nur die höhere Zelle einer Stufe ist
  Hindernis. Für den Boden daneben wirkt die Stufe wie eine Wand an der
  Stufenkante (der Gang neben der Treppe behält 8 Zellen; wäre auch die
  untere Zelle Hindernis, verlöre er eine). Die erhöhte Seite verliert
  dafür ihre Randzellen samt Erosion, schmale Rampen schrumpfen: Lauf 2
  (1,2 m) behält 4 Zellen, Lauf 1 an der Wand 6 (Keller 5). An den Treppen
  stehen seit den Wänden genau dort Wände, wo vorher diese Randzellen lagen.
  Die begehbaren Zellen um alle sieben Treppen sind deshalb dieselben
  geblieben; nur im Keller entfallen 7 Zellen neben dem Antritt. Der Abstand zu
  den Treppenwänden ist überall mindestens 0,28 m
  (`city_nav_grid/tests/mini_stair_walls.rs`).
- **Radius:** höchstens 100 Zellen (`GridSettings`), da Zeit und Speicher
  der Erosion mit R/C wachsen; `AgentShape.radius` negativ → `None`.

### P1 bis P3

**Festgelegt (Peter, 2026-12-22):** Alle drei gelten wie umgesetzt.

- **P1 Haltestellendach:** Jede Möbel-Grundfläche ist ein Hindernis, auch das
  Dach, gleich den Kollidern aus 3.1b. Stelle: `nav::blocks_nav`.
- **P2 Slot-Ziel der Abnahme 1:** der erste Zugangspunkt in
  `access_mm`-Reihenfolge, der begehbar ist und von allen Portalpunkten der
  Kachel erreicht wird (wie Regel 5). Stelle: `slot_target` in
  `city_nav_grid/tests/mini_nav.rs`. Absicht für 3.4 (Umsetzung, nicht
  Teil der Festlegung): dieselbe Regel, vom Eintrittspunkt der Kachel aus.
- **P3 Treppenhäuser ohne Hoftür:** Weg von jeder Tür bzw. (Keller) vom
  Antritt zu einem Prüfpunkt mindestens 0,5 m hinter dem Fußabdruck, in allen
  zehn Orten mit Treppe, dazu die Gangzeile in der Mitte des Fußabdrucks.
  Wörtlich (Haustür → Hoftür) nur in `a_stairs_0` und `b_stairs_0`, in
  `c_stairs_0` Haustür → Wohnungstüren. Stelle: `STAIR_CHECK_BEHIND_MM`.

### Messwerte (`mini`, Release, `tests/mini_nav_perf.rs`)

**Festgelegt (Peter, 2026-12-22):** Die 50-ms-Grenze für den Bau aller Kacheln
bleibt Pflicht in der CI. Zellenzahlen mit Möbeln nach #140 und #141 und mit
den Wänden um die Treppen (vorher 351 635 / 276 578).

| Größe | Wert | vorab geschätzt (Obergrenze) |
| --- | --- | --- |
| Kacheln | 75 | 75 |
| Zellen gesamt | 437 355 | ≤ 437 355 |
| bedeckt / begehbar ohne Möbel | 369 578 / 297 918 | ≈ 371 000 / ≈ 299 000 |
| bedeckt / begehbar mit Möbeln | 351 049 / 276 571 | – |
| `payload` gesamt | 2 188 596 B | ≤ 2,2 MB |
| größte Kachel | `a_cellar` 23 364 Zellen, 116 846 B | 23 364, ≤ 117 kB |
| Bau aller Kacheln (Minimum aus 5) | ≈ 10 ms (9–12 ms in Ruhe, unter Last bis 21 ms) | < 50 ms |
| Dekodieren der größten Kachel | 0,04–0,09 ms | – |

*Nachtrag (2027-01-01):* Mit dem Waschraum sind es 76 Kacheln, mit Möbeln und Kulisse 437 369
Zellen, davon 240 725 begehbar. Der Bau dauert 11 ms.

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
  (im Modell 138 bzw. 2 981 Verstöße bei beliebigen Möbelkanten bzw. Kanten
  auf Zellmitten).
- **Naive Erosion:** etwa fünfmal teurer; sie bleibt als Referenz im Test.
- **Glättungstoleranz `max_step` (250 mm):** Die Glättung hätte den Knick
  Boden → Lauf überspringen können (bis 259 mm Abweichung).

## Folgen

- 3.4 nutzt `NavPortal.points` und hängt das Treppenstück zwischen zwei
  Kachelwege; das Slot-Endstück kommt dazu. Die Endpunkthöhe von
  `find_path` ist die Zellhöhe (oben), nicht die des Portalpunkts.
- `NavPoint` und `NavPortal` liegen seit 3.4 neben `NavGeometry` in
  `city_nav::geometry` (Notiz 0037). `city_graybox` exportiert sie weiter
  unter dem alten Pfad.
- Validator ohne Befunde ⇒ Wege vorhanden (Invariante oben).
- Kein Neuaufbau zur Laufzeit im MVP; `rebuild_tile` ist nur getestet.
- Keine Änderung der Simulation: Die Determinismus-Hashes bleiben gleich.
- `city_graybox` und `city_nav_grid` hängen nur als Dev-Abhängigkeit
  voneinander ab (Invariantentest bzw. Abnahmetests).
- Später prüfen: Dekodieren je `find_path` (Cache in 3.4?), mehrlagige
  Zellen für den Blender-Import, Kopfhöhe (`agent_height`) ab Version 2,
  P1 neu mit dem genaueren Kollider aus 3.7.
