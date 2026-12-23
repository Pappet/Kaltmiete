# 0044 – Tageslicht in der Ansicht

- **Status:** vorgeschlagen
- **Datum:** 2026-12-23
- **Phase:** 3 (M3, Aufgabe 3.11, Issue #126)
- **Bezug:** 0033 (Fenster, Tageslichtanteil, Fläche → Raum), 0034 (Sonnenbahn und
  Raumlicht), 0037 (Gleiten), 0041 (First-Person, Türblätter)

## Kontext

Die Regeln stehen in Notiz 0034: Sonnenstand und Helligkeit draußen aus einer
Tabelle, dazu je Raum, ob Licht brennt. Hier geht es darum, wie beides ins Bild
kommt.

Räume sollen dunkler sein als draußen, und jeder Raum hat sein eigenes Licht.
`mini` hat 64 Räume; so viele Lampen mit Schatten sind für das Gate zu teuer. Ohne
Schatten schiene jede durch die Wände. Auch Bevys Umgebungslicht gilt für alles
gleich.

**Festgelegt (Peter, 2026-12-22):** Standard ist Tageslicht (`--licht tag`). Nachts
bleiben draußen rund 10 % Restlicht, sodass man den Weg noch sieht. Taste `T`
schaltet das Arbeitslicht. Schlafende zählen nicht als Belegung, Raumlicht geht
unter 150 ‰ an. Das Gate misst mit festem Licht und Schatten, Tageslicht zusätzlich.

**Festgelegt (Peter, 2026-12-23), nach Vergleichsbildern:** Das Licht folgt der Uhr.
Um 07:45 ist der Boden deutlich heller als zuerst gebaut, Lampen sind heller und
bleiben warm, die Nacht bleibt so dunkel, wie sie ist.

## Entscheidung

### Eine Textur mit der Helligkeit je Raum

- Eine kleine Textur (`LightMap`) hat je Raum eine Spalte, dazu eine für draußen.
  Die ersten sechs Zeilen stehen für die sechs Richtungen einer Fläche, die übrigen
  16 für Kapseln, von oben nach unten.
- Alle Materialien nehmen ihr Umgebungslicht aus dieser Textur (`emissive_texture`,
  mit der Grundfarbe verrechnet). Jede Fläche zeigt mit ihrer UV auf Raum und
  Richtung. Bevys eigenes Umgebungslicht ist bei Tag aus.
- Je Frame wird nur die Textur neu gemalt, und nur, wenn sich etwas ändert. Meshes
  und Materialien bleiben gleich.

| Was | Spalte |
| --- | --- |
| Wände, Böden, Decken, Laibungen, Scheiben | der Raum vor der Fläche (`lit_faces`, Notiz 0033) |
| Möbel | der Raum des Objekts |
| Zargen | je Hälfte der Raum auf ihrer Seite |
| Türblätter | je Seite der Raum, zu dem sie bei geschlossener Tür zeigt |
| Kapseln | der Raum, in dem der Fuß steht, wie beim Raumlicht; auch beim Gleiten und in jedem Zeitfaktor. Je Raum gibt es ein Mesh, beim Wechsel wird es getauscht |

### Sonne

- Eine Richtungslampe mit Schatten steht nach der Tabelle, bruchteilgenau zwischen
  den Minuten, und blendet unter 6° Höhe aus. Steht sie auf 0, ist sie abgeschaltet
  und kostet keine Schatten.
- **Verborgenes wirft Schatten:** Der Schnitt blendet Decken, Dächer und obere
  Stockwerke aus. Sonst schiene die Sonne von oben in die Räume. Diese Teile liegen
  bei Tag auf einer Ebene (`SHADOW_LAYER`), die nur die Sonne sieht. Klick, Kollider
  und Beschriftungen fragen den Schnitt, nicht die Sichtbarkeit; für sie ändert
  sich nichts. Verborgene Scheiben, Türen und Möbel werfen keinen Schatten.
- **Ein verborgenes Dach wirft Schatten wie eines von 0,8 m Dicke** (`RoofShadow`),
  sonst 0,2 m. Bevy sieht im Schatten etwas über der Fläche nach (`shadow_normal_bias`).
  Auf Mauerkronen und Füllern gleich unter dem Dach wanderten deshalb helle Streifen.
  Dafür ist der Schatten eines Hauses länger, solange das Dach verborgen ist: mittags
  rund 1,7 m, um 09:00 und 15:00 rund 3,7 m. Mit `C` springt er. Erprobt ist die Dicke
  bei 16:9 und einer Schattenkarte von 2048; der Abstand hängt an deren Auflösung.
  Vorläufig, Frage 6. Ein kleinerer Bias half auch, machte aber Streifen auf Hauswände und
  Rasen.

### Lampen blenden über

Eine Lampe braucht rund eine Viertelsekunde Echtzeit bis zwei Drittel. Bei 120×
schaltete ein Treppenhaus sonst bis zu fünfmal je Sekunde an und aus. In Aufnahmen
gilt der Zustand sofort.

### Arbeitslicht

`--licht fest`, Taste `T` und die Zeile `licht fest` einer Serie zeigen das Bild von
vorher: gleich helles Umgebungslicht, feste Sonne, Gegenlicht, Textur schwarz. Die
Serien `m3`, `m3-lod0` und `moebel` haben die Zeile; ihre Bilder wichen beim Umbau
nur in einzelnen Kantenpixeln ab (höchstens 83 von 921 600).

### Bei „Max“ steht das Arbeitslicht

„Max“ rechnet rund einen Spieltag je Echtsekunde, auf schnellen Rechnern mehr. Mit
Licht nach der Uhr würde das ganze Bild im selben Takt hell und dunkel. Das ist
unangenehm, und ab etwa drei Blitzen je Sekunde kann es Menschen mit
Lichtempfindlichkeit schaden. Deshalb zeigt die Ansicht bei laufendem „Max“ das
Arbeitslicht (`ShownLight`). In der Pause und bei jedem anderen Tempo gilt wieder
das gewählte Licht. Bei 120× dauert ein Tag eine Minute, da blitzt nichts.
Vorläufig, Frage 5.

### Werte

Morgen, Nacht und Lampen sind festgelegt (siehe oben), der Rest ist vorläufig.

| Größe | Wert |
| --- | --- |
| Himmel | Tag sRGB 0,70 / 0,80 / 0,90, Nacht 0,07 / 0,09 / 0,16, Dämmerung ±7° mit 0,90 / 0,66 / 0,48 |
| Sonne | 4 000 lx × Helligkeit draußen; am Horizont sRGB 1,0 / 0,66 / 0,40, ab 15° fast weiß |
| Himmelslicht | 0,72 × 1,25 · h / (h + 0,25), h ist die Helligkeit draußen von 0 bis 1. Um 07:45 sind das rund 60 % des Mittags statt 23 %, am Abend spiegelbildlich; innen davon die Hälfte × Tageslichtanteil |
| Restlicht | 0,28, immer und überall. Im Bild ist die Nacht damit rund 7 bis 9 % so hell wie der Mittag, weil Bevys Farbkurve dunkle Töne drückt |
| Lampe | linear 1,56 / 1,26 / 0,85, also heller als das volle Himmelslicht |
| Weißes Texel | 900 cd/m² statt 500 im Umgebungslicht, damit die Lampen in die Textur passen |
| Richtung einer Fläche | oben 1,0, Süd 0,95, Ost 0,88, West 0,84, Nord 0,78, unten 0,6 |

## Alternativen

- **Eine Lampe je Raum:** ohne Schatten scheint sie durch Wände, mit Schatten ist sie
  bei 64 Räumen zu teuer.
- **Ein Material je Raum:** mehr Zeichenaufrufe, und jeder Lichtwechsel ändert
  Materialien statt weniger Bildpunkte.
- **Farbe an den Ecken der Meshes:** Bei jedem Lichtwechsel müssten die Meshes neu
  auf die Grafikkarte.
- **Bei „Max“ Himmel und Sonne in Echtzeit nachführen:** Das Bild zeigte dann ein
  Licht, das zu keiner Uhrzeit passt, und die Schatten kreisten weiter.
- **Eigener Shader:** liefe auch, müsste aber jedes Bevy-Update mitmachen.
- **Kapseln mit zwei Räumen überblenden:** an der Türlinie weicher, aber die Wände
  daneben haben dort dieselbe harte Kante.

## Grenzen

- Raumlicht ist flach: kein Ort der Lampe, keine Schatten von Möbeln, eine harte
  Kante an der Türlinie. Licht fällt nicht durch Türen und Fenster nach draußen.
- Draußen gibt es keine Laternen.
- Im Schnitt liegen Schatten und Fensterflecken der verborgenen Stockwerke auf dem
  Boden, im Schnitt „Keller“ also Schatten ohne Haus.
- Im Schnitt liegen mittags helle Flecken auf Mauerkronen über Türen.
  Wahrscheinlich fällt dort Sonne durch das verborgene Stockwerk darüber auf die
  Türschwelle, denn verborgene Türblätter werfen keinen Schatten.
- Weiter als 180 m von der Kamera weg gibt es keine Schatten, Räume liegen dann ganz
  in der Sonne. Alle benannten Kamerapunkte sind näher, nur im freien Flug kommt man
  so weit weg.
- `--no-shadows` lässt die Sonne bei Tag durch Wände scheinen. Die Option ist für die
  Fehlersuche; dort passt `--licht fest`.
- Geprüft ist das Bild nur mit Lavapipe. Auf einer echten Karte noch ansehen:
  feine Linien an Stößen in Bewegung und Schatten am Wandfuß.

## Kosten

Gemessen am 2026-12-23 im Container mit 4 geteilten Kernen und Lavapipe, 1280 × 720,
MSAA 4, Schatten, Debug-Build mit optimierten Abhängigkeiten. Für echte
Grafikkarten zählen nur die Verhältnisse, und auch die nur grob.

| Szene (30 s, 1×) | Mittel mit Tageslicht | Mittel mit festem Licht |
| --- | ---: | ---: |
| Übersicht 12:00 | 6,9 FPS | 7,0 FPS |
| Übersicht 08:00 | 7,2 FPS | 6,9 FPS |
| Treppenhaus 08:00, First-Person | 2,8 FPS | 3,0 FPS |

- Tageslicht und festes Licht liegen im Rauschen der Messung.
- **Beide sind langsamer als vor dem Umbau**, auf Lavapipe um etwa 5 bis 20 % der
  Bildrate (zwei Wechsel zwischen altem und neuem Stand, fünf Gate-Szenen mit festem
  Licht). Jeder Bildpunkt liest jetzt eine Textur mehr. Das erklärt nicht alles: Bei
  320 × 180 bleibt die Übersicht rund 10 % langsamer, Treppenhaus und Bäckerei liegen
  dort im Rauschen. Was der Rest ist, ist nicht belegt; mögliche Ursache sind die
  eigenen Meshes je Türblatt und je Raum. Ob es auf einer Grafikkarte zählt, zeigt
  erst eine Messung auf Peters Rechnern: `--messen` vor und nach dem Umbau, dazu
  `--messen licht`.
- Auf der CPU kostet das Licht je Bild rund 0,25 ms bei voller Optimierung (Raumlicht,
  Sonne, Vergleich mit dem letzten Stand). Kommt ein Neumalen der Textur dazu, sind
  es 0,07 ms mehr. Bei 55 FPS hat ein Bild 18 ms. Festes Licht kostet nichts.

## Offene Fragen an Peter

1. **Gefallen Farben und Helligkeiten?** Beantwortet am 2026-12-23, siehe oben.
2. **Reicht das Restlicht auf der Fahrbahn?** Die Nacht bleibt, wie sie ist (Peter,
   2026-12-23). Die Fahrbahn ist fast schwarz, weil ihr Asphalt so dunkel ist; wenn
   das stört, wird der Asphalt heller, nicht die Nacht.
3. **Sollen Lampen überblenden?** Vorläufig ja, eine Viertelsekunde.
4. **Soll `--no-shadows` bei Tag auch die Sonne abschalten?** Vorläufig nicht.
5. **Passt das Arbeitslicht bei „Max“?** Vorläufig ja. Ohne Blitzen ginge auch ein
   festes Mittagslicht; die Uhrzeit sähe man in beiden Fällen nur an der Uhr.
6. **Ist der längere Schatten verborgener Dächer in Ordnung?** Vorläufig ja. Ohne ihn
   wandern auf Mauerkronen und Füllern Streifen.
7. Aus Notiz 0034 weiter offen: Datum und Breite der Sonnenbahn, Tafel und Maklerbüro
   als Läden, Licht auf Treppen. Aus Notiz 0033: Tageslichtanteil außerhalb der
   Simulation.

## Folgen

- Die Simulation liest nichts davon; Hashes und Snapshots bleiben gleich.
- Neue Körper in der Ansicht brauchen ein Material aus der `LightMap` und eine
  Spalte. Ohne sie sind sie bei Tag nur dort hell, wo die Sonne hinscheint.
- Neue Serien zeigen Tageslicht. Wer Lage und Form prüft, setzt `licht fest`.
