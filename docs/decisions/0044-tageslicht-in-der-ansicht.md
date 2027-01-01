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
| Wände, Böden, Decken, Laibungen, Scheiben | der Raum vor der Fläche (`lit_faces`, Notiz 0033); verdeckte Flächen spart `drawn_faces` zum Teil ein |
| Möbel | der Raum des Objekts |
| Zargen | je Hälfte der Raum auf ihrer Seite |
| Türblätter | je Seite der Raum, zu dem sie bei geschlossener Tür zeigt |
| Kapseln | der Raum, in dem der Fuß steht, wie beim Raumlicht; auch beim Gleiten und in jedem Zeitfaktor. Je Raum gibt es ein Mesh, beim Wechsel wird es getauscht |

### Sonne

- Eine Richtungslampe mit Schatten steht nach der Tabelle, bruchteilgenau zwischen
  den Minuten, und blendet unter 6° Höhe aus. Steht sie auf 0, ist sie abgeschaltet
  und kostet keine Schatten. Nur in den ersten 60 Bildern bleibt sie an, ohne Licht:
  Sonst entstünde die Pipeline der Schatten nach einem Start in der Nacht erst bei
  Sonnenaufgang oder beim ersten `T`, mitten im Spiel.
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
- **Der Schatten der Sonne beginnt 0,5 m hinter dem Auge** (`SHADOW_START`), zuerst
  0,5 m davor. Was nicht in der Schattenkarte liegt, hält Bevy für besonnt, und der
  Spieler kommt mit dem Auge bis auf 0,3 m an eine Wand heran. Auf Innenseiten nach
  Osten und Süden lag vormittags deshalb ein heller Keil mit scharfer Kante, der wie
  eine aufgeschnittene Wand aussah. Genau am Auge zu beginnen reicht nicht: Bevy sieht
  bis zu 0,2 m vor der Fläche nach, und mit der Sonne im Rücken liegt dieser Punkt
  hinter der Kamera.

### Lampen blenden über und leuchten im Zeitraffer nach

Eine Lampe braucht rund eine Viertelsekunde Echtzeit bis zwei Drittel. Bei 120×
schaltete ein Treppenhaus sonst bis zu sechsmal je Sekunde an und aus. In Aufnahmen
gilt der Zustand sofort.

Das Überblenden allein reichte bei 120× nicht: Ein Treppenhaus wurde trotzdem mehrmals je
Sekunde hell und dunkel, und ab etwa drei Blitzen je Sekunde kann das schaden (siehe
„Max“). Deshalb brennt eine Lampe bei 20× und 120× nach dem letzten Bewohner noch eine
Echtsekunde weiter (`LAMP_HOLD`, Issue #196), wie an einem Zeitschalter. Zwischen zweimal
Ausgehen liegt damit immer mehr als eine Sekunde. In jeder Sekunde gibt es also höchstens
zwei Wechsel, egal wie die Bewohner gehen. Vorläufig, Frage 3.

- Bei 120× ist eine Echtsekunde eine halbe Spielstunde. So lange bleibt es auch hell,
  wenn jemand zu Bett geht oder ein Laden schließt.
- Bei 1× und 5× ändert sich nichts. Beim Wechsel dorthin endet das Nachleuchten sofort.
- Die Sekunde läuft auch in der Pause ab. Danach hängt das Bild wie in Aufnahmen nur vom
  Tick ab. Die Regel in `city_scene::light` bleibt ohne Gedächtnis.
- Das Arbeitslicht beendet Nachleuchten und Überblenden. Wer zurückschaltet, sieht bei
  jedem Tempo sofort den Zustand der Szene.

Gemessen an der Textur über alle 64 Räume von `mini`. Ein Wechsel ist hier eine Änderung um
mehr als 20 % in **eine** Richtung, einmal Aufblitzen zählt also zweimal. Angegeben sind
die meisten Wechsel eines Raums in einer Echtsekunde und die Räume mit mehr als zwei:

| Tempo | Seed | Spieltage | Bilder/s | vorher | nachher |
| --- | ---: | ---: | ---: | ---: | ---: |
| 120× | 1 | 7 | 60 | 9 (46 Räume) | 2 (0) |
| 120× | 2 | 3 | 60 | 9 (44) | 2 (0) |
| 120× | 3 | 3 | 60 | 9 (41) | 2 (0) |
| 120× | 1 | 3 | 30 | 9 (38) | 2 (0) |
| 120× | 1 | 2 | 144 | 9 (32) | 2 (0) |
| 20× | 1 | 1 | 60 | 5 (16) | 2 (0) |
| 5× | 1 | 1 | 60 | 3 (4) | unverändert |

Hier stand vorher „höchstens dreimal je Sekunde heller und wieder dunkler“. Diese Zahl ließ
sich nicht nachstellen; mit der Zählung oben ergab derselbe Stand 9 Wechsel in eine Richtung.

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
das gewählte Licht. Bei 120× dauert ein Tag 48 s (Notiz 0038). Himmel und Sonne
werden darin nur einmal hell und wieder dunkel, sie blitzen also nicht. Zu den Lampen im Treppenhaus siehe oben.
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

**Auf einer echten Grafikkarte** (Radeon 890M, 2880 × 1800, 2026-12-23) kostet das
Tageslicht gegenüber dem Arbeitslicht in der Übersicht 4 bis 5 % der mittleren Bildrate
und nichts Sichtbares im 1-%-Tief; im Treppenhaus bremst es nicht (`docs/perf/m3.md`).

Davor gemessen am 2026-12-23 im Container mit 4 geteilten Kernen und Lavapipe, ohne Fenster,
1280 × 720, MSAA 4, Schatten, Debug-Build mit optimierten Abhängigkeiten. Für echte
Grafikkarten zählen nur die Verhältnisse, und auch die nur grob. Angegeben ist die
Zeit je Bild als Median aus Paaren abwechselnder Läufe, in Klammern sein
95-%-Bereich.

- **Tageslicht gegen festes Licht** (10 Paare): Übersicht um 12:00 −5,0 % (−8,1 bis
  +1,6), Treppenhaus in First-Person um 08:00 +6,3 % (+2,2 bis +8,5).
- **Festes Licht gegen den Stand vor dem Umbau** (20 Paare, die Hälfte davon noch ohne
  die Oberseiten der Zargenpfosten):

| Szene | zuerst | mit `drawn_faces` |
| --- | ---: | ---: |
| Treppenhaus | +7,0 % (+3,3 bis +9,5) | −0,7 % (−4,5 bis +2,6) |
| Übersicht 5× | +7,6 % (+5,7 bis +9,4) | +4,1 % (+2,7 bis +8,2) |
| Bäckerei | +3,6 % (+0,7 bis +5,0) | +3,8 % (+0,6 bis +8,1) |
| Treppenhaus, 320 × 180 | +10,6 % (+6,8 bis +13,9) | +2,9 % (−0,6 bis +6,1) |
| Übersicht 5×, 320 × 180 | +10,2 % (+6,5 bis +11,8) | +6,9 % (+5,6 bis +8,7) |

- **Hauptursache waren mehr Flächen.** `lit_faces` teilt Wände an den Raumgrenzen
  (7 442 statt 5 472 Flächen), und die Zargen bestehen aus Hälften. Das Hauptbild
  hatte 21 bis 30 % mehr Ecken. In einem Programm, das die Teile blockweise abschaltet
  (20 Runden), änderte sich die Bildzeit so:

| Abgeschaltet | Übersicht | Treppenhaus | Übersicht, 320 × 180 | Treppenhaus, 320 × 180 |
| --- | ---: | ---: | ---: | ---: |
| Teilung der Wände und Zargen | −3,3 % (−5,4 bis −2,0) | −4,4 % (−9,4 bis +0,5) | −6,4 % (−7,8 bis −4,6) | −5,4 % (−7,8 bis −3,8) |
| Lichttextur und UV | −0,8 % (−2,4 bis +0,3) | −5,2 % (−7,2 bis −0,3) | −1,2 % (−5,0 bis +1,7) | −0,7 % (−1,8 bis +0,6) |
| eigene Meshes je Türblatt und Raum, Schattenebene der Sonne | −1,7 % (−3,1 bis −0,4) | +0,7 % (−2,8 bis +3,6) | −1,2 % (−2,5 bis +0,8) | −1,0 % (−2,0 bis +1,1) |

- In der Bäckerei bringt kein Teil allein einen Gewinn über dem Rauschen.
- **Abhilfe:** `drawn_faces` legt Teilstücke zusammen und lässt verdeckte Seiten nach
  unten und Norden weg. Es bleiben 5 719 Flächen und 5 bis 7 % mehr Ecken als vor dem
  Umbau. Gegen den ersten Stand spart das im Treppenhaus 6,4 % (5,3 bis 7,7); in
  Übersicht und Bäckerei ist kein Gewinn gesichert.
- **Woran der Rest in der Übersicht liegt, ist offen.** An den Flächen der Wände wohl
  nicht: Mit ungeteilten Seiten wie vor dem Umbau blieben bei 320 × 180 noch 4,6 %
  Mehrkosten (3,3 bis 6,9, 12 Paare). Die verdeckten Seiten zur Sonne kosten zwar
  vermutlich Zeit (3,4 %, −0,5 bis +5,0, 12 Paare), es gab sie aber schon vorher.
- **Alle verdeckten Flächen weglassen geht nicht.** Das wären 4 337, und die
  Mehrkosten waren damit nicht mehr messbar. Es fiel aber Sonne durch die Fugen
  zwischen den Boxen, als heller Fleck im Zimmer. Eigene, geschlossene Meshes nur für
  die Schatten könnten beides verbinden. Das ist nicht gebaut und nicht gemessen.
- Die Zahl der Meshes stieg von 172 auf rund 280, je nach Räumen mit Kapseln.
  Materialien (32) und Sammelaufrufe (2 im Hauptbild, 2 je Schattenstufe) blieben
  gleich.
- Dass Ecken so viel kosten, liegt vermutlich an Lavapipe, das alles auf der CPU
  rechnet. Ob vom Umbau auf einer Grafikkarte etwas zu merken ist, zeigt erst
  `--messen` auf Peters Rechnern, vor und nach dem Umbau, dazu `--messen licht`.
- Auf der CPU kostet das Licht je Bild rund 0,25 ms bei voller Optimierung (Raumlicht,
  Sonne, Vergleich mit dem letzten Stand). Kommt ein Neumalen der Textur dazu, sind
  es 0,07 ms mehr. Bei 55 FPS hat ein Bild 18 ms. Festes Licht kostet nichts.

## Nachtrag: Figuren im Raumlicht (#210, 2026-12-26)

Eine Kapsel hat eine Farbe, eine Figur mehrere. Das Leuchten trägt aber die Farbe des
Körpers schon in sich, denn Bevy rechnet die Farbe der Ecken nur in die Grundfarbe ein,
nicht ins Leuchten. In der `LightMap` hätte also jede Farbe eine eigene Zeile gebraucht.

- **Figuren haben eine zweite Textur**, `FigureLight`: eine Spalte je Bewohner und je
  Farbe ein Block mit 16 Zeilen von den Füßen bis zum Scheitel. Darin steht das Licht des
  Raums aus der `LightMap`, mal der Farbe. Eine Ecke zeigt mit ihrer UV auf Farbe und
  Höhe, das Material verschiebt nur die Spalte. Das Mesh kennt weder Raum noch Bewohner,
  und an der Tür wird kein Mesh getauscht. Gemalt wird nur, was sich ändert.
- **Die Textur rechnet mit 16 Bit Gleitkomma**, bei 64 Spalten 128 KB. Mit 8 Bit gäbe es
  im Dunkeln Stufen, weil Licht und Farbe zusammen darin stehen.
- Die Breite steht beim Start fest (nächstes Vielfaches von 64). Wer keine Spalte mehr
  bekommt, bleibt Kapsel. In `mini` kommt das nicht vor.
- **Geprüft:** Derselbe Körper als Kapsel und als Figur, mit Lavapipe gezeichnet, mit und
  ohne Sonne: höchstens 1 von 255 Unterschied (`figur_ist_so_hell_wie_die_kapsel`).

- Schatten wirft eine grobe Form auf der Schattenebene, vorläufig auch dann, wenn der
  Schnitt den Bewohner verbirgt (Notiz 0034, Frage 3 an Peter).

## Nachtrag: Lichtschalter (#247, 2026-12-30)

Der Spieler schaltet Licht jetzt am Schalter, und Bewohner machen nur dort welches, wo sie
bleiben. Zeitlicht im Treppenhaus und Licht nach Öffnungszeit bleiben. Texturen, Werte und
Nachleuchten ändern sich nicht (Notiz 0068).

## Nachtrag: Lampen (#278, 2027-01-01)

Lampen zeigen, woher das Raumlicht kommt, und leuchten so stark wie dieses. Die Textur hat dafür
eigene Zeilen je leuchtender Oberfläche (Notiz 0085).

## Offene Fragen an Peter

1. **Gefallen Farben und Helligkeiten?** Beantwortet am 2026-12-23, siehe oben.
2. **Reicht das Restlicht auf der Fahrbahn?** Die Nacht bleibt, wie sie ist (Peter,
   2026-12-23). Die Fahrbahn ist fast schwarz, weil ihr Asphalt so dunkel ist; wenn
   das stört, wird der Asphalt heller, nicht die Nacht.
3. **Sollen Lampen überblenden und im Zeitraffer nachleuchten?** Vorläufig ja: eine
   Viertelsekunde überblenden, bei 20× und 120× eine Echtsekunde nachleuchten (Issue #196).
   Die Alternative, länger zu überblenden, ist nicht gebaut. Viel kürzer als eine Sekunde
   darf es nicht sein, sonst sind höchstens zwei Wechsel je Sekunde nicht mehr sicher.
   Soll auch 5× nachleuchten? Dort gibt es vereinzelt drei Wechsel. Und stört es, dass es
   bei 120× nach Zubettgehen und Ladenschluss eine halbe Spielstunde hell bleibt?
4. **Soll `--no-shadows` bei Tag auch die Sonne abschalten?** Vorläufig nicht.
5. **Passt das Arbeitslicht bei „Max“?** Vorläufig ja. Ohne Blitzen ginge auch ein
   festes Mittagslicht; die Uhrzeit sähe man in beiden Fällen nur an der Uhr.
6. **Ist der längere Schatten verborgener Dächer in Ordnung?** Vorläufig ja. Ohne ihn
   wandern auf Mauerkronen und Füllern Streifen.
7. Aus Notiz 0034 weiter offen: Datum und Breite der Sonnenbahn, Tafel und Maklerbüro
   als Läden, Licht auf Treppen. Aus Notiz 0033: Tageslichtanteil außerhalb der
   Simulation.

## Folgen

- Zeigt der Schnitt künftig Wände oder Böden einzeln, muss `drawn_faces` das wissen,
  sonst fehlen dort Flächen. Der Test `gezeichnet_ist_alles_was_frei_liegt` prüft es.
- Steht die Sonne einmal im Norden, etwa morgens im Sommer, muss `drawn_faces` auch die
  Nordseiten behalten. Der Test `sonne_nie_von_unten` schlägt dann an.
- Die Simulation liest nichts davon; Hashes und Snapshots bleiben gleich.
- Neue Körper in der Ansicht brauchen ein Material aus der `LightMap` (Figuren: aus
  `FigureLight`) und eine Spalte. Ohne sie sind sie bei Tag nur dort hell, wo die Sonne hinscheint.
- Neue Serien zeigen Tageslicht. Wer Lage und Form prüft, setzt `licht fest`.
