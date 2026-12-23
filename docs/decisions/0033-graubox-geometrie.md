# 0033 – Graubox-Geometrie und Koordinaten

- **Status:** vorgeschlagen
- **Datum:** 2026-12-21
- **Phase:** 3 (M3, Aufgabe 3.1a)
- **Bezug:** 0004 (rechtwinklige Graubox, Raster-Navigation), 0005 (Grafikstil
  Graubox), 0006 (Ortsgraph), 0010 (Möbel-Pose folgt mit der Darstellung)

## Kontext

M3 macht das Mini-Viertel in 3D begehbar. Bisher kennen die Grundrisse in
`content/districts/mini.ron` nur Rechtecke im 0,5-m-Raster, Stockwerke und
Portalpositionen. Wände, Decken, Türöffnungen und Treppen gibt es nicht.

Aus diesen Daten sollen Render-Meshes (3.1a), Kollider (3.1b) und die
Nav-Eingabe (3.2) entstehen, und zwar ohne neue Felder in `city_content` und
ohne Änderung an `city_sim`. Jede andere Lage der Rechtecke oder Portale
würde Wegkosten, Tagesabläufe und Hashes verschieben.

## Entscheidung

**Eine reine Crate `city_graybox`** (ohne Bevy, in `scripts/check-sim-deps.sh`
und im CI-Job `sim`) erzeugt aus `DistrictDef` und `DistrictLayout` eine
sortierte Liste achsparalleler Boxen. Jede Box trägt Art (`floor`, `ceiling`,
`wall`, `stairs`, `landing`, `stair_wall`, `filler`, `roof`), Gebäude,
Stockwerk und Ort.
Sortiert wird nach (Gebäude, Stockwerk, Art, Position). Intern rechnet die
Crate in ganzen Millimetern, die Ausgabe ist in Metern. Dieselbe Liste ist die
Quelle für Meshes, Kollider und Nav-Eingabe. Geometrie-Befunde sammelt sie in
`Graybox::findings`, ab 3.1b meldet sie der Validator.

### Koordinaten

| Größe | Grundriss | Welt (`city_core::Vec3`, Bevy) |
| --- | --- | --- |
| Ost | `x` | `+X` |
| Süd | `y` (Häuser bei `y < 0`) | `+Z` |
| Höhe | `floor` | `Y = floor × FLOOR_HEIGHT_METERS` (3,0 m) |
| Norden | `−y` | `−Z` |

- **Stockwerkshöhe:** Einzige Quelle bleibt `city_nav::FLOOR_HEIGHT_METERS`.
  Die Wegkosten der Treppen hängen seit #115 an
  `city_nav::STAIR_PATH_METERS_PER_FLOOR` (Lauflänge der Podesttreppe), die aus
  denselben Maßen folgt (Test `stair_path_constant_matches_geometry` in
  `city_graybox`, Notiz 0039).
- **Blickrichtung:** Slots haben `facing` 0° als Blick entlang +Z, der Spieler
  hat `yaw` 0° als Blick entlang −Z. Beide drehen positiv gegen den
  Uhrzeigersinn, von oben gesehen. Für ein Objekt ohne eigene Drehung gilt
  `yaw = facing + 180°`. Die Umrechnung steht einmal in
  `city_core::geom::slot_facing_to_yaw`. Heute kommen nur 0° und 180° vor;
  kein bestehender Wert ändert sich.
- **Abstrakte Orte** haben kein Rechteck und werden nicht dargestellt.

### Maße (umgesetzt)

| Element | Regel |
| --- | --- |
| Boden | je Raum und Außenzone eine Platte über das ganze Rechteck (sie schließt unter den Türöffnungen die Wandlinie), 0,1 m dick, Oberkante bei `Y = floor × 3,0`; Außenzonen bei `Y = 0`. Bodenstücke, die nach dem Abzug des Treppenlochs ganz im Wandband liegen, entfallen (ihre Seitenfläche läge auf der Wandinnenseite) |
| Decke | je Raum eine Platte von 2,8 bis 2,9 m über dem Boden, also 0,1 m dick, **innerhalb der Wände** (Rechteck um 0,1 m eingerückt, keine Überdeckung mit den Wandoberseiten). Lichte Höhe 2,8 m. Im Beobachtermodus ausgeblendet (`C` oder `--decken` blendet sie ein) |
| Wand | 0,2 m dick, **mittig auf jeder Rechteckkante**, von der Unterkante der Bodenplatte (−0,1 m) bis zur Oberkante der Decke (2,9 m), also genau ein Stockwerk hoch. So schließen die Wände übereinanderliegender Stockwerke lückenlos aneinander (keine Fuge in der Fassade), und bei ausgeblendeten Decken bleibt kein Schlitz. Kanten werden je (Gebäude, Stockwerk) vereinigt; eine gemeinsame Kante zweier Räume ergibt eine Wand. Zwischen Außenzonen steht keine Wand |
| Ecken | Abschnitte entlang Welt-X ragen an den Linienenden 0,1 m über, Abschnitte entlang Welt-Z nicht |
| Türöffnung | 1,0 × 2,1 m je `Door`- und `Passage`-Portal, mittig auf der Portalposition, auf der gemeinsamen Kante, ab der Bodenoberkante; Sturz von 2,1 bis 2,9 m. Unter der Öffnung schließen die Bodenplatten der beiden Orte die Wandlinie (kein eigenes Schwellenstück, dessen Oberseite mit den Böden flimmern würde). Liegt die Position auf keiner gemeinsamen Kante, ist das ein Befund. Ragt die Öffnung über das Kantenende, wird sie gekürzt (Befund). Liegt sie bündig am Ende einer Wandlinie oder schneidet eine Querwand sie an, ist das ebenfalls ein Befund (Tür in der Ecke) |
| Treppe | je `Stairs`-Portal eine zweiläufige Podesttreppe, Grundfläche 2,4 × 3,4 m. Je Lauf 9 Steigungen zu 1,5/9 m (auf mm gerundet, unter `max_step_height` 0,25 m) und 8 Auftritte zu 0,275 m, Laufbreite 1,2 m, Podest 1,2 m tief und 0,2 m dick. Jede Stufe ist ein Block von einer Steigung Höhe, damit unter der nächsten Treppe ≥ 2,1 m Kopfhöhe bleiben |
| Lage der Treppe | im Schnitt der Rechtecke beider Räume (Treppenhaus), Längsachse entlang der langen Seite, an einer Längswand (Vorrang Ost bzw. Süd), entlang der Achse auf der Portalposition. Antritt und Austritt am Nord- bzw. Westende, Podest am anderen Ende; Lauf 1 an der Wand, Lauf 2 innen. So liegen gestapelte Treppen deckungsgleich übereinander, die Kellertreppe unter der Treppe EG → 1. OG. Schneidet die Treppe die 0,9-m-Vorzone einer Tür, wird sie in 0,1-m-Schritten verschoben, die kleinste Verschiebung zuerst. Bleibt kein Durchgang von 1,2 m, ist das ein Befund |
| Wände um die Treppe | 0,1 m dick, **in der Grundfläche** der Treppe, je Stockwerk vom Boden bis zur Decke: außen an Lauf 2 (3,4 m), hinten am Podest (volle Breite) und zwischen den Läufen vom Antritt bis zum Podest (2,2 m). Liegt an einer Seite eine Raumwand an, entfällt die eigene. Vorn ist die Treppe offen, außer im obersten Stockwerk: Über Lauf 1 ist dort ein Loch, davor steht eine Wand über die Breite von Lauf 1. Die mittlere Wand steht ganz auf der Seite von Lauf 2, damit alle Wände auf dem 0,1-m-Raster der Navigation liegen (Notiz 0036). Stufen, Podest und Rampen reichen nur bis an die Wände: Lauf 1 ist licht 1,2 m breit, im Keller von Haus A 1,1 m, Lauf 2 1,0 m wie eine Tür, das Podest 1,1 m tief |
| Aussparung | über jeder Treppe ihre Grundfläche in der Decke des unteren und im Boden des oberen Stockwerks |
| Lücke | Fläche der Gebäudehülle ohne Raum, je Stockwerk ein geschlossener Block (`filler`) von −0,1 bis 2,9 m innerhalb der Wände (um 0,1 m eingerückt); ihre Kanten gehen wie Raumkanten in die Wände ein. Die Hülle ist das Hüllrechteck aller Raumrechtecke des Gebäudes über alle Stockwerke |
| Dach | flache Platte über dem obersten Stockwerk je Gebäude, 0,2 m dick, Hüllrechteck plus 0,1 m (deckt die Außenwände) |
| Fenster | nach fester Regel in den Außenwänden, etwa alle 3 m, keins zur Gasse und keins auf der Breite einer Treppe im selben Raum, auch nicht an der Wand gegenüber (Issue #126, `city_graybox/src/windows.rs`). Sie stehen in einer eigenen Liste: In den Boxen bleibt die Wand zu, also auch für Kollider, Navigation und Möbel. Löcher und Scheiben gibt es nur in der Ansicht |
| Tageslichtanteil | je Raum 8 × Glasfläche / Bodenfläche zwischen den Wänden, höchstens 1000 ‰ (`room_daylight`). Abweichung vom Projektplan, der ihn in `RoomClimate` führt: Er liegt in `city_graybox`, weil die Simulation ihn nicht liest; so bleibt ihr Zustand gleich. Vorläufig, Frage an Peter |
| Fläche → Raum | `lit_faces` teilt die Seiten einer Box an den Raumgrenzen und nennt je Stück den Raum 1 mm davor, für das Raumlicht der Ansicht (Notizen 0034 und 0044). Laibungen teilen sich auf der Wandlinie, die Unterseite einer Bodenplatte gehört zum Raum darunter, die Kante eines Dachs zum Stockwerk darüber (nur bei angebauten höheren Häusern steht dort ein Raum). Außenzonen und die Oberseiten von Wand, Decke, Füller und Dach gelten als draußen, damit der Grundriss im Schnitt nachts lesbar bleibt. Die Ansicht zeichnet `drawn_faces`: dasselbe, sparsamer an den Stellen, an denen sich Boxen berühren. Seiten, auf die die Sonne scheinen kann, bleiben dort geschlossen |
| Bordstein | keiner (Straße und Gehwege liegen gleich hoch) |

Abweichungen vom Entwurf: Wände reichen von der Unterkante der Bodenplatte
bis zur Oberkante der Decke statt „bis zur Decke“. Ausgespart
sind die Decke des unteren und der Boden des oberen Stockwerks. Der
Wortlaut „Boden und Decke des oberen Stockwerks“ hätte das oberste
Stockwerk zum Dach hin geöffnet. Die Treppe hat 8 statt 9 Auftritte, sonst
ginge die Grundfläche von 3,4 m nicht auf.

### Mini-Viertel

558 Boxen, 60 Türöffnungen, 7 Treppen und 5 Lücken (25, 96, 96, 40 und
24 m²), 0 Befunde (seit #115 mit 11 statt 8 Außenzonen, vorher 521 Boxen; 34
Boxen sind Wände um die Treppen). Keine zwei Wände gleicher Richtung überlappen sich;
Wände verschiedener Richtung berühren sich nur an Ecken und T-Stößen. Der `insta`-Snapshot
`crates/city_graybox/tests/snapshots/mini_graybox__mini_boxes.snap` hält die
Liste fest.

### Ansicht in `city_view`

Je (Gebäude, Stockwerk, Darstellungsart) entsteht ein Mesh, auch für die
Fensterscheiben (`view_boxes` und `panes`, Issue #126). Im
Beobachtermodus sind Decken und Dächer ausgeblendet; dazu kommt der
Stockwerk-Schnitt (alle Stockwerke bis N). Der Aufnahme-Modus
`--headless --screenshot` rendert ohne Fenster über Lavapipe, mit synchroner
Pipeline-Kompilierung und Bereitschaftsprüfung. Zeigen weniger als 10 % der
Pixel etwas anderes als den Himmel, endet er mit Exit-Code 3 (Grobprüfung
aus dem Entwurf, §2.5). Kamerapunkte liegen auf F1–F6; die Ziffern bleiben
für den Zeitfaktor (PR B) frei. Start und Tasten stehen in `docs/compat.md`.

## Alternativen

- **Dreiecks-Meshes direkt aus dem Grundriss:** Damit gäbe es keine
  gemeinsame Quelle für Kollider und Nav-Eingabe. Boxen reichen für eine
  rechtwinklige Graubox (0004).
- **Wände innen an der Kante statt mittig:** Dann stünden an jeder
  gemeinsamen Kante zwei Wände, und die Räume würden kleiner als ihr
  Rechteck.
- **Treppe mittig im Treppenhaus:** Daneben bliebe je 0,7 m, nach Abzug des
  Agentenradius nur eine Rasterzelle. An der Ostwand bleibt ein Gang von
  1,4 m.
- **Stockwerk 3,2 m wie im Baukasten** (`projektplan.md`): Das ändert die
  Kosten jeder Treppenkante, damit auch Tagesabläufe, Snapshots und Hashes
  (Frage F4).
- **Bevys `FreeCamera` statt eigener Flugkamera:** braucht das Feature
  `free_camera` und einen Neubau von Bevy (E7).

## Folgen

- `city_content` und `city_sim` bleiben unverändert, ebenso die Hashes der
  Determinismus-Prüfung und die Snapshots der Tagesabläufe.
- Wand- und Türmaße leben nur im Generator und lassen sich ohne Folgen für die
  Simulation ändern. Die Stockwerkshöhe nicht.
- Treppenlöcher haben statt eines Geländers Wände (Tabelle oben). Kein Weg
  führt über eine offene Kante; `city_graybox/tests/stair_walls.rs` prüft das
  für alle sieben Treppen. Die Grundfläche der Treppe ist gleich geblieben,
  also auch Standpunkte, Möbel, Wegkosten und Ortsgraph.
- Auf dem untersten Stockwerk (Keller von Haus A, Erdgeschoss von B und C) ist
  unter Lauf 2 eine vorn offene Nische.
- Flächen ohne Zone (zum Beispiel zwischen den Häusern) haben keinen Boden.
  `city_view` zeigt dort ein Gelände unter dem Viertel.
- Verschoben wird je Treppe, nicht je Treppenstapel. Gestapelte Treppen
  könnten dadurch auseinanderlaufen; im Mini-Viertel ist die Verschiebung
  überall 0. Die Wände um die Treppen schlössen dann das Loch der unteren
  Treppe nicht ganz. Zwei Gebäude mit gemeinsamer Kante bekämen doppelte Wände.

**Festgelegt (Peter, 2026-12-21, F4):** Stockwerk 3,0 m, lichte Höhe 2,8 m,
Wände 0,2 m mittig, Türöffnung 1,0 × 2,1 m (Option a, umgesetzt).

**Festgelegt (Peter, 2026-12-22):** Wände an den Treppen, nach seinem Rundgang:
an der offenen Seite, hinten am Podest und in der Mitte zwischen beiden Läufen.
Die vordere Wand im obersten Stockwerk kam bei der Umsetzung dazu; sonst bliebe
dort das Loch über Lauf 1 offen.

**Offen (Peter, bei der Abnahme von 3.1a):**

- **F2, Einblick in Gebäude:** (a) keine Decken und Dächer, dazu der
  Stockwerk-Schnitt („Puppenhaus“, umgesetzt und bis auf Weiteres festgelegt);
  (b) Wände und Decken zwischen Kamera und Blickpunkt ausblenden („Röntgen“);
  (c) geschlossene Häuser. In First-Person sind Decken immer da.
