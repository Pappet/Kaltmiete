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

Das Umgebungslicht kommt am Tag aus einer Textur mit einem Texel je Raum und
Blickrichtung (Notiz 0044). Alle Ecken eines Dreiecks müssen auf dasselbe Texel zeigen.
Die Lichtkoordinate hängt also am einzelnen Möbel, nicht am Modell.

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

**5. `--messen` sagt, was im Bild war.** Die Tabelle nennt „Modelle (n von m Typen)“
oder „Kästen“. Fehlt ein Modell, zählt die Messung nicht für das Gate.

**6. Modelle geändert.** Die Haltestelle hat keinen eigenen Mast mehr: Er stand 41 cm
neben der Grundfläche und steckte im nächsten Wartehäuschen. Das H-Schild sitzt auf dem
Dach, der Fahrplankasten am hinteren Pfosten. Sieben Modelle haben weniger Dreiecke bei
gleicher Hülle (Heizkörper, Tafelausgabe, Theke und Brotregal der Bäckerei, Stehtisch,
Dusche, Wasserhahn).

## Alternativen

- **Bevys glTF-Lader, eine Szene je Möbel:** 1 305 Teile, und an jedem müssten Material
  und Lichtkoordinaten ersetzt werden. Aufnahmen und Messung müssten auf das Laden warten.
- **Ein geteiltes Mesh je Modell:** Es kann keinen Raum tragen. Dafür bräuchte es ein
  Mesh je Typ, Raum und Drehung oder einen eigenen Shader.
- **Kästen als unsichtbare Schattenwerfer, je Raum statt je Stockwerk zusammenführen:**
  Gegenmittel, falls die Messung auf der Radeon das Ziel verfehlt. Bis dahin nicht gebaut.

## Folgen

| `mini` | Kästen | Modelle |
| --- | ---: | ---: |
| Meshes der Möbel | 83 | 430 |
| Dreiecke der Möbel | 4 464 | 193 090 |

Mit den alten Quellen wären es rund 253 000 Dreiecke. 99 verschiedene Materialien.
Unter Lavapipe kostet ein Bild (1280 × 720, Rechenzeit, kleinster von drei Läufen auf
einem ausgelasteten Rechner) in der Übersicht 516 statt 368 ms und im Treppenhaus 844
statt 705 ms. Über eine echte Grafikkarte sagt das nichts.

**Grenzen:**

- **Bildrate offen.** Ob das Ziel von 55 FPS im Treppenhaus hält (dort waren es mit
  Kästen 68), zeigt nur `--messen` auf der Radeon.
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

1. **H-Schild auf dem Dach statt am Mast?** Vorläufig ja.
2. **Backofen, Kassen, Anzeigen und Fahrplan leuchten immer,** auch nachts und bei
   kaltem Ofen? Vorläufig ja, bis es Zustandsstufen gibt.
3. **Sitzende auf Toilette und Sofa:** Die Kapsel sitzt vor dem Becken und an der
   Sofakante, weil der Slot dort liegt. So lassen, bis es Figuren gibt? Vorläufig ja; den
   Slot zu verschieben ändert die Simulation.
4. **Messung mit Kästen zählt nicht für das Gate?** Vorläufig ja.
5. **Unsichtbare Kanten** in First-Person an Dusche, Wartehäuschen und Stehtisch:
   eigenes Issue? Empfehlung: ja, erst ansehen, ob es stört.
