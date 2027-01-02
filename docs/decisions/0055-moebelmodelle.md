# 0055 – Modelle für Möbel und Türblätter in der Ansicht

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 3 (Issue #207)
- **Ergänzt:** 0033 und 0034 (Ansicht), 0035 (Posen und Grundflächen), 0037
  (Haltungen), 0041 (Türen), 0044 (Tageslicht)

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
schaltet alle Modelle ab, `--assets DIR` nennt einen anderen Ordner. Kein Test braucht
GLBs aus `assets/`; einer misst dort Sofa, Toilette, Bett und Dusche nach, wenn sie
gebaut sind (Plätze der Figuren, Notiz 0054).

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

**7. Türblätter (ergänzt 2026-12-25).** Jede der 60 Türen in `mini` zeigt das Blatt ihrer
Art. Es zählen nur die Einheiten der beiden Orte; der Content bleibt unverändert, die
drei Pfade stehen in `doors.rs`:

| Regel | Blatt | in `mini` |
| --- | --- | ---: |
| gleiche Einheit auf beiden Seiten | Zimmertür | 35 |
| sonst, eine Seite ist eine Wohnung | Wohnungstür mit Spion | 15 |
| alles Übrige: Läden, Büro, Gemeindezentrum, Haus- und Hoftüren | Tür mit Glas | 10 |

- **Haustüren haben Glas** (vorläufig, Frage an Peter 7). Mit der Wohnungstür hätten sie einen Spion zur Straße und
  sähen innen aus wie die Türen daneben. Mit Glas sieht man vom Flur die Straße und
  erkennt den Ausgang.
- **Klinke gegenüber dem Band, Spion außen:** Das Band steht immer an derselben Seite der
  Öffnung, außen ist mal die eine, mal die andere Seite der Wand. Das Modell wird dafür
  vorn und hinten gespiegelt. Drehen brächte die Klinke ans Band.
- **Öffnen, Verdecken und Kollider rechnen weiter mit dem Quader** des Blatts
  (0,90 × 2,05 × 0,04 m). Auch Türen mit Glas halten Fadenkreuz und Namensschilder auf,
  obwohl man hindurchsieht: Der Hinweis soll nicht durch eine geschlossene Tür greifen,
  und die Regel soll nicht davon abhängen, ob ein GLB gebaut ist. Ab 0,9 m geht die Tür
  ohnehin auf, außer sie ist gesperrt (Notiz 0043); dann soll der Hinweis erst recht nicht
  hindurchgreifen. Fenster lassen Schilder dagegen durch. Vorläufig, Frage an Peter 8.
- **Licht je Dreieck** nach dem Raum, in den es bei geschlossener Tür ragt. Deshalb hat
  jede Tür eigene Meshes, eines je Oberfläche; Materialien sind geteilt.
- **Schatten** wirft der Quader, bei Glas die grobe Form des Rahmens ohne die Scheibe: Die
  Sonne scheint durch die Ladentür auf den Boden. Beides ist je Art ein geteiltes Mesh.
- **Ohne GLB,** mit defektem GLB oder `--kaesten` bleibt das einfarbige Blatt von vorher.
  `--messen` nennt „Türen“ in einer eigenen Zeile; fehlt eines der drei Blätter, zählt die
  Messung nicht für das Gate.
- **Quellen geändert:** Die Klinken ragen 3 statt rund 6 cm vor. Vorher steckten sie bei
  offener Tür in Möbeln, die gleich neben dem freien Feld stehen (Dusche in A1). Sie
  haben weniger Segmente (Wohnungstür 552 statt 648 Dreiecke, Zimmertür 348 statt 460,
  Ladentür 300 statt 380). Wohnungstüren sind braun und Zimmertüren buchefarben; cremeweiß
  verschwanden sie vor den hellen Wänden.

## Alternativen

- **Bevys glTF-Lader, eine Szene je Möbel:** 1 305 Teile, und an jedem müssten Material
  und Lichtkoordinaten ersetzt werden. Aufnahmen und Messung müssten auf das Laden warten.
- **Ein geteiltes Mesh je Modell:** Es kann keinen Raum tragen. Dafür bräuchte es ein
  Mesh je Typ, Raum und Drehung oder einen eigenen Shader.
- **Türart im Content nennen:** Das änderte die Prüfsumme, ältere Aufnahmen und
  Spielstände gälten als „anderer Content“. Die Einheiten sagen schon alles.
- **Kästen als unsichtbare Schattenwerfer:** noch weniger Dreiecke, aber der Kasten
  umschließt das Modell und verdunkelt es selbst. Das Bett ginge bis zum Kopfteil, der
  Schlafende läge im Schatten.
- **Je Raum statt je Stockwerk zusammenführen:** Gegenmittel, falls die Messung auf der
  Radeon das Ziel verfehlt. Sie hat es erfüllt (`docs/perf/m3.md`), also nicht gebaut.

## Folgen

| `mini` | Kästen | Modelle |
| --- | ---: | ---: |
| Meshes der Möbel | 83 | 430 |
| Dreiecke der Möbel | 4 464 | 193 090 |
| dazu je Stufe der Schattenkarte, höchstens | 4 464 | 58 450 |

Stand vor dem Pfand: Seither stehen Getränkekühler, Pfandautomat und sechs Mülltonnen
in `mini`, zusammen 14 842 Dreiecke mehr, also 207 932. Die Szenen unten sind nicht neu
gezählt.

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

**Türblätter** an denselben Kamerapunkten (`--licht fest`), alles mit Möbelmodellen,
gezählt in Bevys Sichtbarkeitslisten. Meshes und Dreiecke sind die des ganzen Bilds:

| Szene | Türen als Quader | Türen als Modelle | davon Türblätter |
| --- | ---: | ---: | ---: |
| Treppenhaus | 277 / 119 812 | 304 / 126 540 | 47 / 6 968 |
| Bäckerei | 175 / 69 130 | 195 / 73 666 | 33 / 4 692 |
| Übersicht | 616 / 240 874 | 701 / 263 614 | 145 / 23 460 |

Je Stufe der Schattenkarte kommen höchstens 720 Dreiecke dazu, die Zahl der Meshes bleibt
dort gleich. Deckendes bleibt bei 2 Sammelaufrufen, die Schatten bei zusammen 6.
Durchsichtiges zeichnet Bevy einzeln: in der Übersicht bis zu 35 statt 25 Aufrufe, im
Treppenhaus 21 statt 15.

**Grenzen:**

- **Bildrate:** Auf der Radeon 890M am 2026-12-26 gemessen, Ziel erfüllt: 1-%-Tief im
  Treppenhaus 72,6 FPS bei verlangten 55 (`docs/perf/m3.md`). Am PC noch nicht gemessen.
- **Alte GLBs erkennt sicher nur die Zahl der Dreiecke.** Vor der Messung
  `./scripts/build-assets.sh` neu laufen lassen, acht Quellen der Möbel und drei der Türen
  sind geändert. In der Messtabelle müssen in `mini` 207932 Dreiecke für die Möbel und
  23460 für die Türen stehen; mit alten Dateien sind es rund 60 000 und 6 000 mehr. Ein
  Vergleich der Dateizeiten hülfe nicht: Git setzt sie beim Auschecken neu. Die ersten
  Türmodelle (#208) meldet schon der Start („passt nicht zum Türblatt“), weil ihre Klinken
  zu weit vorstehen. Zu sehen sind sie trotzdem, und sie zählen als „3 von 3 Arten“.
- Was dünner als 5 cm ist (Griffe, Rohre), wirft oft keinen Schatten.
- Der Leser kennt nur, was die Modelle nutzen: Dreiecke, Farben und Werte als Zahlen.
  Ein Modell mit Textur gilt als defekt.
- Leuchtendes beleuchtet nichts anderes und kennt keinen Zustand, außer an Lampen (Notiz 0085).
- Im Arbeitslicht (`--licht fest`) glänzt Metall auch in geschlossenen Räumen: Das
  Gegenlicht dort wirft keinen Schatten. Im Tageslicht gibt es dieses Licht nicht.
- Schiebetüren an den Läden werden beim Öffnen schmaler (0,25 s), Glas und Klinke mit
  ihnen.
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
4. **Messung mit Kästen oder mit Türen als Quader zählt nicht für das Gate?** Vorläufig ja.
5. **Unsichtbare Kanten** in First-Person an Dusche, Wartehäuschen und Stehtisch:
   eigenes Issue? Empfehlung: ja, erst ansehen, ob es stört.
6. **Grobe Schatten** (Raster 5 cm), dünne Griffe und Rohre oft ohne Schatten? Vorläufig
   ja; im Bild ist es kaum zu sehen.
7. **Haustüren und Gemeindezentrum mit der Ladentür aus Glas?** Vorläufig ja.
8. **Halten Türen mit Glas Fadenkreuz und Namensschilder weiter auf?** Vorläufig ja.
9. **Farben:** Wohnungstüren braun, Zimmertüren Buche? Vorläufig ja; im hellen Creme der
   ersten Fassung waren sie vor den Wänden kaum zu sehen.
10. **Klinke an den Schiebetüren der Läden?** Vorläufig ja, ein eigenes Blatt mit
    Griffstange wäre ein neues Modell.

## Nachtrag: Möbel hinter Wänden nicht zeichnen (Issue #363, 2027-01-02)

**Entscheidung:** Möbel sind je Raum zusammengefasst statt je Stockwerk, draußen je Feld von 8 m, im Bild
und für die Schatten. In First-Person fehlen sie, wenn man sie nicht sehen kann. Es gilt dieselbe Prüfung wie
für die Kulisse (`city_view::sight`, Notiz 0075), eine zweite gibt es nicht. Peter hat am 2027-01-02
zugestimmt.

- **Zustand, Taste `M` und Schnitt** bleiben unberührt: Jede Ecke trägt weiter die Nummer ihres Möbels, und
  weggelassen wird über die Ebene des Meshes, nicht über seine Sichtbarkeit.
- **Zwei Tests** sichern die Prüfung für Möbel und Kulisse: Jedes Stück, das aus einem Raum oder von draußen
  frei zu sehen ist, wird gezeichnet. Und jedes Stück, dessen Schatten die Sonne aus seinem Raum
  hinauswirft, wirft ihn auch dann, wenn der Raum nicht zu sehen ist.

Gezählt beim Einlaufen von `--messen`, mit Kapseln statt Figuren und ohne Schichtmaterial, je Zelle Meshes /
Dreiecke. Schatten: beide Stufen der Schattenkarte zusammen.

| Szene | Möbel im Bild, vorher | nachher | Möbel im Schatten, vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Treppenhaus | 215 / 127 844 | 8 / 3 068 | 26 / 132 926 | 20 / 9 524 |
| Bäckerei | 155 / 78 352 | 183 / 70 346 | 14 / 73 578 | 54 / 66 737 |
| Übersicht | 547 / 241 484 | 885 / 241 484 | 26 / 132 926 | 127 / 132 298 |

- **Treppenhaus, alles zusammen:** 69 438 statt 194 214 Dreiecke im Bild, 268 146 statt 391 548 im Schatten.
- **Im Beobachter** bringt es fast nichts und kostet Meshes: In der Übersicht sind es 4 529 statt 4 191.
  Zeichenaufrufe bleiben drei für Deckendes, für Durchsichtiges sind es dort 116 statt 107.
- **Rechenzeit:** kein Unterschied über der Streuung, drei Läufe je Szene im Container (Median). In der
  Übersicht braucht die Prüfung samt Bevys Sichtbarkeit 1,57 bis 1,63 ms statt 1,52 bis 1,57 ms, der
  Hauptthread 17,2 bis 18,4 ms statt 17,2 bis 18,3 ms.
- Die Bildrate auf einer Grafikkarte ist nicht gemessen.
