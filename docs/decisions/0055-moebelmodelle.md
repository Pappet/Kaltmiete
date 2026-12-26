# 0055 – Möbelmodelle in der Ansicht

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 3 (Issue #207)
- **Ergänzt:** 0033 und 0034 (Ansicht), 0035 (Posen und Grundflächen), 0037
  (Haltungen), 0044 (Tageslicht)

## Kontext

`city_view` zeigte jedes Möbel als farbigen Quader. Zu 18 Objekttypen mit 186 Möbeln in
`mini` gibt es Modelle (`model` in `content/objects.ron`), gebaut aus den
`.sculta`-Quellen. Die GLBs liegen nicht im Repository; CI und Tests haben keine.

Das Raumlicht (Notiz 0044) hängt am einzelnen Möbel, je nach Raum und Drehung. Deshalb
kann ein Modell nicht einfach mehrfach verwendet werden.

## Entscheidung

**1. Beim Start lesen, dann zusammenführen.** `city_view` liest die GLBs einmal
synchron mit der Crate `gltf`, die `city_import` schon benutzt, und führt sie je
Gebäude, Stockwerk und Material zusammen, mit den Lichtkoordinaten des Raums. Schnitt
und Taste `M` wirken wie bei den Quadern.

- Gleiche Materialien verschiedener Dateien fallen über ihre Werte zusammen.
- Die Lage ist die Pose aus Notiz 0035, die Höhe der Boden des Stockwerks.
- Metall spiegelt das Raumlicht in seiner Farbe, wie in Bevys Shader. Für alles andere
  bleibt die Rechnung gleich.
- Glas liegt in eigenen Meshes und wirft keinen Schatten.
- **Schatten werfen grobe Formen**, nicht die Modelle: je Stockwerk ein Mesh, in dem
  Ecken innerhalb von 5 cm zusammenfallen und das nur die Sonne sieht. Bevy zeichnet
  alles, was Schatten wirft, für jede der zwei Stufen der Schattenkarte noch einmal; mit
  den Modellen selbst waren das im Treppenhaus 80 % aller Möbeldreiecke. Im Bild ist der Unterschied kaum zu
  finden (Serie „Möbelmodelle“: höchstens 0,3 % der Bildpunkte, an Schattenkanten).

**2. Nur Ansicht.** Simulation, Content, Grundflächen und Kollider bleiben, wie sie
sind. Bedienung und Fadenkreuz rechnen weiter mit der Grundfläche.

**3. Ohne GLB ein Kasten.** Fehlt eine Datei oder ist sie defekt, bleibt dieser Typ
der Quader von vorher, und der Start meldet Typ und Grund. Ein Modell, das mehr als 1 cm
von der Grundfläche abweicht, erscheint mit Meldung; höher darf es sein. `--kaesten`
schaltet alle Modelle ab, `--assets DIR` nennt einen anderen Ordner. Kein Test liest
GLBs aus `assets/`.

**4. Liegehöhe aus dem Modell.** Schlafende lagen auf der Oberkante der Grundfläche,
beim Bett dem Kopfteil in 0,92 m. Mit Modell liegen sie auf der obersten Fläche unter
dem Slot-Punkt, der Decke in 0,51 m.

**5. `--messen` sagt, was im Bild war.** Die Tabelle nennt „Modelle (n von m Typen, x
Dreiecke)“ oder „Kästen“. Fehlt ein Modell, zählt die Messung nicht für das Gate.

**6. Modelle geändert.** Die Haltestelle hat keinen eigenen Mast mehr: Er stand 41 cm
neben der Grundfläche und steckte im nächsten Wartehäuschen. Das H-Schild sitzt auf dem
Dach, der Fahrplankasten am hinteren Pfosten. Sieben Modelle haben weniger Dreiecke bei
gleicher Hülle (Heizkörper, Tafelausgabe, Theke und Brotregal der Bäckerei, Stehtisch,
Dusche, Wasserhahn). Der Bildschirm der Kasse in der Bäckerei zeigt jetzt zum Personal;
er war nach vorn unten gekippt.

## Alternativen

- **Bevys glTF-Lader, eine Szene je Möbel:** 1 305 Teile, und an jedem müssten Material
  und Lichtkoordinaten ersetzt werden. Aufnahmen und Messung müssten auf das Laden warten.
- **Ein geteiltes Mesh je Modell:** Es kann keinen Raum tragen. Dafür bräuchte es ein
  Mesh je Typ, Raum und Drehung oder einen eigenen Shader.
- **Kästen als unsichtbare Schattenwerfer:** noch weniger Dreiecke, aber der Kasten
  umschließt das Modell und verdunkelt es selbst. Das Bett ginge bis zum Kopfteil, der
  Schlafende läge im Schatten.
- **Je Raum statt je Stockwerk zusammenführen:** Gegenmittel, falls die Messung auf der
  Radeon das Ziel verfehlt. Bis dahin nicht gebaut.

## Folgen

| `mini` | Kästen | Modelle |
| --- | ---: | ---: |
| Meshes der Möbel | 83 | 430 |
| Dreiecke der Möbel | 4 464 | 193 090 |
| dazu je Stufe der Schattenkarte, höchstens | 4 464 | 58 450 |

Dazu kommt mit Modellen je Stockwerk ein Mesh für die Schatten. Mit den alten Quellen
wären es rund 253 000 Dreiecke. 99 verschiedene Materialien.

Dreiecke der Möbel je Bild, an den Kamerapunkten von `--messen` (Arbeitslicht):

| Szene | im Bild | mit Schatten der Modelle | mit groben Schatten (höchstens) |
| --- | ---: | ---: | ---: |
| Treppenhaus | 98 748 | 483 784 | 215 648 |
| Bäckerei | 55 024 | 225 316 | 171 924 |
| Übersicht | 193 090 | 577 614 | 309 990 |

Die ersten beiden Spalten sind in Bevys Sichtbarkeitslisten gezählt, die letzte ist
gerechnet: Bild plus zweimal alle groben Formen. Mit Kästen sind es höchstens rund
13 000. Zeichenaufrufe sind kein Engpass, Bevy fasst die Meshes zu wenigen
Sammelaufrufen zusammen.

Unter Lavapipe kostet ein Bild (1280 × 720, Rechenzeit, kleinster von zwei Läufen auf
einem ausgelasteten Rechner) in der Übersicht 514 statt 374 ms und im Treppenhaus 894
statt 744 ms. Die groben Schatten sparen dort nur 1 bis 3 %. Über eine echte Grafikkarte
sagt das nichts.

**Grenzen:**

- **Bildrate offen.** Ob das Ziel von 55 FPS im Treppenhaus hält (dort waren es mit
  Kästen 68), zeigt nur `--messen` auf der Radeon.
- **Alte GLBs fallen nicht von selbst auf.** Vor der Messung `./scripts/build-assets.sh`
  neu laufen lassen, acht Quellen sind geändert. In der Messtabelle müssen in `mini`
  193090 Dreiecke stehen; mit alten Dateien sind es rund 60 000 mehr. Ein Vergleich der
  Dateizeiten hülfe nicht: Git setzt sie beim Auschecken neu.
- Was dünner als 5 cm ist (Griffe, Rohre), wirft oft keinen Schatten.
- Der Leser kennt nur, was die Modelle nutzen: Dreiecke, Farben und Werte als Zahlen.
  Ein Modell mit Textur gilt als defekt.
- Leuchtendes beleuchtet nichts anderes und kennt keinen Zustand.
- Im Arbeitslicht (`--licht fest`) glänzt Metall auch in geschlossenen Räumen: Das
  Gegenlicht dort wirft keinen Schatten. Im Tageslicht gibt es dieses Licht nicht.
- Slot-Marker (`N`) auf Bett, Sofa, Dusche und Haltestelle sitzen auf der Oberkante der
  Grundfläche und schweben über dem Modell.
- Der Kommentar zur Haltestelle in `content/objects.ron` spricht noch vom Mast. Die
  Prüfsumme des Contents zählt Kommentare mit; eine Änderung ließe ältere Aufnahmen und
  Spielstände als „anderer Content“ gelten. Er kann mit der nächsten Änderung dort mit.

## Fragen an Peter

1. **H-Schild auf dem Dach statt am Mast?** Vorläufig ja. Drei Häuschen nebeneinander
   tragen damit drei Schilder.
2. **Backofen, Kassen, Anzeigen und Fahrplan leuchten immer,** auch nachts und bei
   kaltem Ofen? Vorläufig ja, bis es Zustandsstufen gibt.
3. **Sitzende auf Toilette und Sofa:** Die Kapsel sitzt vor dem Becken; auf dem
   Sofa steckt sie zu gut zwei Dritteln im Polster und steht dabei auf dem Boden
   (`modelle_25_fp_sofa`), weil der Slot dort liegt. So lassen, bis es Figuren gibt? Vorläufig ja; den
   Slot zu verschieben ändert die Simulation.
4. **Messung mit Kästen zählt nicht für das Gate?** Vorläufig ja.
5. **Unsichtbare Kanten** in First-Person an Dusche, Wartehäuschen und Stehtisch:
   eigenes Issue? Empfehlung: ja, erst ansehen, ob es stört.
6. **Grobe Schatten** (Raster 5 cm), dünne Griffe und Rohre oft ohne Schatten? Vorläufig
   ja; im Bild ist es kaum zu sehen.
