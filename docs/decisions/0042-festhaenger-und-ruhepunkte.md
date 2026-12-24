# 0042 – Festhänger und Ruhepunkte

- **Status:** vorgeschlagen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.6, Issue #121)
- **Bezug:** 0008 (Umweg und „Ziel unerreichbar“), 0036 (Raster-Navigation),
  0037 (Bewegung in LOD 0), 0040 (LOD-Zuweisung); Projektplan,
  „Festhänger-Erkennung“

## Kontext

Issue #121 will, dass niemand in LOD 0 festhängt, und nennt dafür zwei der vier
Stufen aus dem Projektplan: einen Ausweichpunkt suchen und sonst neu planen oder
abbrechen. Ein Wächter soll nach 48 und 360 Ticks ohne Fortschritt eingreifen.

Das Issue entstand, bevor feststand, dass der Körper der Simulation folgt (Notiz
0037). Seitdem gilt:

- Die Ankunft kommt aus dem Ortsgraphen. Die Simulation liest nie einen Körper.
- Ein laufender Weg hängt nur von der Zeit ab, er kann nicht stocken.
- Der Ablauf in LOD 0 ist der von LOD 2. Griffe eine Stufe aus LOD 0 in den Task
  ein, hinge der Tag der Bewohner davon ab, wohin der Spieler schaut.

Offen waren aus 0037 außerdem zwei Reste: Untätige am selben Standpunkt stehen
ineinander, und wen ein Abbruch auf der Kante stehen lässt, der bleibt dort. Den
zweiten Rest hat ein eigener PR behoben; er ist hier mit beschrieben.

## Entscheidung

### Was ein Festhänger ist

Ein Festhänger ist ein Körper, der sichtbar falsch ist. Es gibt genau drei Arten,
`NavStats::stuck()` ist ihre Summe:

| Art | Bedeutung |
| --- | --- |
| Ersatzstrecke | Kein Weg im Netz, der Körper geht gerade durch Wand oder Möbel. |
| Abgleich | Kein Fußweg zum Ort, der Körper springt. |
| Verspätung | Er kommt mehr als 360 Ticks (12 s bei 1×) nach der Simulation an. |

`last_stuck` nennt Bewohner, Ort, Zeit und Art des letzten.

**Nicht als Festhänger gezählt** wird, wer nach einem Abbruch auf der Kante steht
(„gestrandet“). Hat er nichts zu tun, geht er nach höchstens 48 Ticks heim (unten), und
das zählt als `sent_home`. Die Regel im Gate behauptet nur, dass kein Körper durch
Wände geht, springt oder viel zu spät kommt.

### Unerreichbare Ziele versetzen

- Ist kein Zugangspunkt eines Slots oder der Standpunkt nicht erreichbar, geht der
  Körper zum nächsten begehbaren Punkt höchstens **1 m** daneben. Danach folgt wie
  immer das gerade Endstück zum Slot. Auf dem Rückweg gilt dasselbe. Das zählt als
  `displaced`, nicht als Festhänger.
- Gesucht wird auf dem Raster der Standpunkte (250 mm), der nächste Punkt zuerst.
- **An einer Tür** hilft das nur halb: Der Körper kommt nah heran, geht dann aber
  ohne Netz durch das, was die Tür versperrt. Das zählt deshalb als
  Ersatzstrecke.
- Findet sich nichts, geht er gerade, wie bisher (Ersatzstrecke).

In geprüftem Content kommt nichts davon vor, denn `--validate` lehnt unerreichbare
Slots und versperrte Türen ab.

### Ruhepunkte: Untätige weichen aus

Ein Untätiger wartet an einem **Ruhepunkt**. Das ist sein Standpunkt oder ein
Rasterpunkt höchstens 1 m daneben, der

- auf dem Netz liegt,
- so viel Abstand zu Rand und Treppen hält wie ein Standpunkt und
- vom Standpunkt aus gerade erreichbar ist, also nicht hinter einem Möbel liegt.

Regeln (`city_sim::nav`, nur LOD 0):

1. **Vom Slot weg** geht er sofort, und zwar gleich zu einem freien Ruhepunkt. Frei
   heißt: **600 mm** Abstand zu allen, die im selben Ort stehen.
2. **Alle 48 Ticks** (1,6 s bei 1×) prüft, wer an einem Ruhepunkt steht, ob ihm
   jemand näher als 600 mm steht. Dann geht er zum nächsten freien.
3. **Reihenfolge:** Die größte `AgentId` entscheidet zuerst. Von zwei Untätigen weicht
   also der mit der größeren. Findet er keinen Platz, weicht der andere.
4. **Kein Platz:** Wer schon ruht, bleibt. Wer vom Slot kommt, geht trotzdem zu seinem
   Standpunkt, damit der Slot frei wird. Beides zählt als `crowded`.
5. **Kein Pendeln:** Man geht nur an Punkte, die zu allen Abstand haben, und kehrt nie
   zurück, wenn der Standpunkt frei wird.
6. **Gestrandete gehen heim** (nächster Abschnitt), und zwar bevor die übrigen
   prüfen. So weicht ihnen keiner aus, der schon ruht.

Als stehend zählt auch, wer am Slot oder in der Schlange steht, und ein Untätiger
schon mit dem Ziel seines Wegs. Wer sonst unterwegs ist, zählt nicht. In LOD 2
ändert sich nichts, dort stehen Untätige weiter ineinander.

### Heimgehen nach einem Abbruch

Bricht ein Task mitten auf der Kante ab, bleibt der Körper stehen, wo er ist. Laut
Simulation ist der Bewohner noch am Ort, an dem die Kante beginnt. Bekommt er im
nächsten Tick eine neue Aufgabe, geht er von dort aus los, wie bisher.

Hat er nichts zu tun, geht er an der nächsten Prüfung heim, also **1 bis 48 Ticks**
nach dem Abbruch (höchstens 1,6 s bei 1×, bis Notiz 0038 2 s). Genau 2 s für jeden
bräuchten ein neues Feld im Zustand, denn der Körper merkt sich nicht, seit wann er
steht.

- **Gestrandet** ist, wer untätig und ohne Weg und Slot in einem anderen Ort steht als
  sein Bewohner oder abseits seiner Ruhepunkte. Das folgt aus `Body` und `Location`.
- **Ziel** ist der nächste freie Ruhepunkt in dem Ort, in dem der Bewohner laut
  Simulation ist. Ist keiner frei, geht er zu seinem Standpunkt (`crowded`).
- **Weg:** wie jeder Weg vom Körper aus durch Türen und über Treppen, auch durch
  mehrere Orte, nie durch Wände. Von einem festen Stück, auf der Treppe oder vor
  einem Slot, geht es erst gerade zurück aufs Netz. Das kann durch das Möbel führen,
  etwa quer durchs Bett (Grenze in 0037, „Abbruch auf einem festen Stück“).
- **Verschlossen:** Eine inzwischen gesperrte Tür hält den Körper nicht auf. Laut
  Simulation ist er schon auf der anderen Seite.
- **Neue Aufgabe unterwegs:** Der nächste Weg beginnt dort, wo der Körper gerade ist.
- **Wer etwas tut oder wartet,** ist nicht untätig und geht nicht heim.
- **Kein Pendeln:** Am Ziel ist niemand mehr gestrandet. Ist ein Standpunkt
  unerreichbar, geht der Körper einmal so nah heran, wie es geht, und bleibt dort.

### Abweichungen vom Issue

| Issue | umgesetzt | Grund |
| --- | --- | --- |
| Wächter nach 48 und 360 Ticks | kein Wächter; 48 Ticks ist der Takt für Untätige, 360 die Schwelle der Verspätung | Auf einem laufenden Weg löst er nie aus: Nach 48 Ticks ist jeder Weg zu Ende oder mindestens 1,5 m weiter (`weg_steht_nie`). |
| Neu planen oder abbrechen aus LOD 0 | nicht gebaut | Der Ablauf hinge an der Kamera. Umweg und Abbruch gibt es in der Simulation seit 0008, in jeder Stufe gleich; `verschlossen_ohne_umweg` prüft es mit Körper. |
| Zähler im Hash | Zähler außerhalb, versetzte Ziele und Ruhepunkte über den `Body` im Hash | Niemand liest die Zähler. Statistik gehört nicht in den Hash. |
| Erwartung `NoUnreachable` | dazu `NoStuckBodies` | `NoUnreachable` zählt Abbrüche der Simulation, das ist dieselbe Zahl wie ohne Körper. |

Alle vier sind **vorläufig**, siehe Fragen.

### Gate, Bericht und Monitor

- **`scenarios/lod0_3_tage.ron`:** `mini`, 3 Tage, 1×. Der Fokus springt alle 30
  Spielminuten weiter, durch 17 Orte (ein Ort je Haus, jeder Außenort).
- **An jedem Tagesende steht er in einem bewohnten Haus.** Die Determinismus-Prüfung
  vergleicht nur die Hashes um Mitternacht; ohne Körper sähe sie dort nichts von LOD
  0. `lod0_3_tage` verlangt, dass jeder Tages-Hash von dem ohne Navigation abweicht.
- **`NoUnreachable`:** Kein Task eines Bewohners bricht mit „Ziel unerreichbar“ ab.
  Scheitert er schon vor dem Losgehen, gibt es kein Ereignis, und die Regel sieht
  das nicht.
- **`NoStuckBodies(min_walks_per_day: 157)`:** kein Festhänger, und an jedem Tag
  gehen Körper mindestens so viele Wege. Sonst wäre die Regel grün, wenn niemand in
  LOD 0 ist. Die Zahl ist die Hälfte des kleinsten Messwerts.
- **Versetzte Ziele** machen das Szenario nicht rot. Das tut erst der Release-Test
  `lod0_3_tage`.
- **Bericht:** je Tag `lod0_wege`, `lod0_festhaenger`, `lod0_versetzt`,
  `lod0_ausgewichen` und `lod0_heimgegangen`, im CSV nur an Tagen mit LOD 0.
- **`city_monitor`** zeigt Festhänger und Wege, bei mehr als 0 rot mit Bewohner, Ort,
  Zeit und Grund. Ging noch kein Körper, steht dort `–`.

### Determinismus

- Kein neues Feld im Zustand, kein Zufall. Alles in ganzen mm, in der Reihenfolge der
  `AgentId`, Prüfung an absoluten Ticks.
- Ohne LOD 0 bleibt jeder Hash gleich (`bdefdfdb5bdf255d`, `bdbac63275599894`,
  `ead552cdc82e718e`), auch mit `--nav grid`. Der maskierte Hash mit LOD 0 bleibt
  der von LOD 2.
- **Hashes mit LOD 0 ändern sich**, sobald jemand ausweicht oder heimgeht. Aufnahmen
  einer Fahrt von vorher passen nicht mehr.

### Vorläufig umgesetzt, Fragen an Peter

1. **Soll ein Untätiger nach einem Abbruch auf der Kante heimgehen?** **Festgelegt
   (Peter, 2026-12-22):** Ja, wer nach dem Abbruch nichts zu tun hat, geht nach rund
   2 s zu seinem Platz. Das ändert die Festlegung aus 0037, dass er stehen bleibt.
   Umgesetzt wie oben: spätestens nach 48 Ticks, rechnerisch im Mittel nach 24
   (gemessen im Median 33, unten). Ungestört steht er dort genau 1 Tick, weil er
   sofort eine neue Aufgabe bekommt.
   **Abweichung seit 1:15 (Notiz 0038), vorläufig, Frage an Peter:** 48 Ticks waren
   bei 1:12 die festgelegten 2 s, jetzt sind es höchstens 1,6 s, im Mittel 0,8 s.
   Bleiben 48 Ticks, oder sollen es 60 sein, also wieder 2 s? Umgesetzt sind 48.
   Empfehlung: so lassen; 60 änderten die Hashes mit LOD 0 und alte Aufnahmen.
2. **Sollen Untätige einander ausweichen?** Vorläufig ja, mit 0,6 m und nur in LOD 0.
   Beim Abstufen springt die Figur dafür bis zu 1 m. Empfehlung: so lassen.
3. **Entfallen Wächter und Abbruch aus LOD 0?** **Festgelegt (Peter, 2026-12-23):**
   Ja, der Wächter fällt weg. Sonst hinge der Tagesablauf davon ab, ob jemand hinschaut.
   Gezählt und in der CI geprüft werden Festhänger weiterhin.
4. **Bleiben die Zähler außerhalb des Hashs?** Vorläufig ja. Empfehlung: ja.
5. **Gehört `NoStuckBodies` zum Gate?** Vorläufig ja. Empfehlung: ja.
6. **Sollen Untätige schon beim Aufstufen auseinander stehen?** Vorläufig nein: Sie
   erscheinen am Standpunkt wie in LOD 2, stehen bis zu 1,6 s ineinander, dann geht
   einer weg. In der Kamerafahrt entstehen so die meisten Ausweichwege. Setzte man
   sie gleich an einen freien Ruhepunkt, spränge die Figur dafür beim Aufstufen um
   bis zu 1 m. Empfehlung: im Fenster ansehen, dann entscheiden.
7. **Verweigerte Tür:** Der Körper geht hinein und kehrt um, weil die Simulation den
   Zutritt erst bei der Ankunft prüft. Das bleibt bis 3.8 so. Empfehlung: ja.
   **Seit #158** hält er vor der Tür (Nachtrag in Notiz 0037).
8. **Soll auch heimgehen, wer nach dem Abbruch ohne Slot wartet?** Vorläufig nein, er
   ist nicht untätig (siehe Grenzen). Empfehlung: so lassen.

## Messwerte

Viertel `mini`, 30 Bewohner, 3 Tage, Seeds 1–36, soweit nichts anderes dasteht.
Sekunden und Minuten sind bei 1:12 gerechnet, 24 Ticks je Echtsekunde; seit Notiz
0038 sind es 30. „Vorher“ ist der Stand vor diesem PR.

| Kamerafahrt `lod0_3_tage` | Ergebnis |
| --- | --- |
| Abbrüche „Ziel unerreichbar“, Festhänger, versetzte Ziele | 0, 0, 0 |
| beide Erwartungen und Determinismus-Prüfung | auf 36 von 36 Seeds erfüllt |
| Wege je Tag | 315 bis 521 |
| Tages-Hashes ungleich denen ohne Navigation | 108 von 108 |
| Ausweichwege | 62; auf den Seeds 1–12 begannen 19 von 22 höchstens 48 Ticks nach dem Aufstufen |
| größter Verzug | 70 Ticks |

| Alle 30 dauerhaft in LOD 0, Summe | vorher | nachher |
| --- | --- | --- |
| Festhänger, versetzte Ziele | 0, – | 0, 0 |
| Paare × Ticks unter 300 mm, beide untätig und stehend | 1 644 597 | 0 |
| Paare × Ticks unter 300 mm, beide untätig, auch gehend | 1 649 015 | 3 553 |
| Ausweichwege | – | 201, je Bewohner höchstens 2 |
| größter Verzug | 13 Ticks | 13 Ticks |

Ein Untätiger stand höchstens 44 Ticks näher als 600 mm neben einem Stehenden.

**Nach einem Abbruch auf der Kante stehen geblieben**, alle 30 dauerhaft in LOD 0,
vor und nach dem Heimgehen:

| Lauf | Fälle | davon länger als 1 Tick | Median davon | längster | Heimwege |
| --- | --- | --- | --- | --- | --- |
| ungestört, 36 Läufe, vorher und nachher gleich | 36 auf 23 Seeds | 0 | – | 1 Tick | 0 |
| Läden gesperrt, 36 Läufe, vorher | 82 | 34 in 22 Läufen | 6 361 Ticks (4,4 min bei 1:12) | 18 241 Ticks (12,7 min bei 1:12, 2,5 Spielstunden) | – |
| Läden gesperrt, 36 Läufe, nachher | 82 | 34 in 22 Läufen | 33 Ticks (1,4 s) | 48 Ticks (2 s) | 34 |

„Gesperrt“ heißt: Bäckerei, Backstube und Kiosk gehen alle 5 Spielminuten auf und zu,
in drei Mustern auf den Seeds 1–12. Das ist künstlich hart und zeigt nur, wie lange so
ein Fall dauern kann, nicht, wie oft er im Spiel vorkäme. Auch dort gab es 0
Festhänger und 0 versetzte Ziele, und der maskierte Hash war in jeder Stunde der von
LOD 2.

Der Test `gestrandet_geht_heim` bricht dazu sechs Spielstunden lang immer wieder alle
ab, die unterwegs sind: 191-mal blieb jemand stehen, davon 116-mal in einem anderen
Ort und 28-mal auf einer Treppe. Keiner stand länger als 48 Ticks, keiner sprang.
Heimwege waren es 198: Sieben Abbrüche trafen genau einen Prüftick, da ging der Körper
sofort los. Das kann nur der Test-Haken, nach einem echten Abbruch entscheidet erst die
Aktionswahl. In 24 weiteren Läufen über 8 Spielstunden mit zufälligen Abbrüchen und
Sperren (Seeds 1–12 und 21–32) gab es ebenfalls keinen Befund; der maskierte Hash war
alle 600 Ticks der von LOD 2.

**Kosten:** Bei 1 bis 9 Heimwegen im selben Tick dauerte der Tick höchstens 1,5 ms
(bester von 5 Läufen). Gehen alle 30 im selben Tick heim, über mehrere Orte hinweg,
sind es einmalig 15 bis 52 ms auf einer belegten Maschine. Das liegt über dem Ziel von
8 ms, ist aber künstlich.

**Voller Ort**, alle 30 untätig im selben Raum, Zeit je Prüftick auf einer geteilten
Maschine:

| Ort | weichen aus | Median je Lauf | größter Wert je Lauf |
| --- | --- | --- | --- |
| Straße `main_street` (6 Läufe) | 16 | 0,3–0,6 ms | 2,8–9,2 ms |
| Keller `a_cellar` (6 Läufe) | 9 | 1,3–2,2 ms | 4,6–12,8 ms |
| Bad `a_flat_1_bath` (5 Läufe) | 4 | 0,2–0,4 ms | 0,4–0,8 ms |
| Treppenhaus `b_stairs_0` (5 Läufe) | 4 | 0,4–0,5 ms | 1,1–8,6 ms |

Über dem Projektziel von 8 ms je Tick lag nur einer der Läufe. Er lief neben
anderen Tests und Bauten; die anderen blieben unter 6,5 ms.

## Alternativen

- **Task abbrechen, wenn der Körper keinen Weg hat:** Der Ablauf hinge an der Kamera,
  die Gleichheit mit LOD 2 wäre verloren.
- **Feste Plätze je Ort auch in LOD 2:** Dann stünde auch von Weitem niemand
  ineinander. Größer, und es änderte den Standpunkt, der im Hash steckt.
- **Prüfung je `AgentId` über die 48 Ticks verteilen:** glättet die Last, aber dann
  hinge vom Tick ab, wer weicht. Nicht nötig, seit die Suche zuerst Abstand und
  Platz prüft und das Netz zuletzt fragt.
- **Punkte neben dem Netz auf die nächste Zelle ziehen:** ergibt etwas mehr
  Ruhepunkte, kostet aber je Punkt eine Frage an das Netz. Es gibt auch so überall
  mindestens zwei neben einem besetzten Standpunkt.
- **Gestrandete als Festhänger zählen:** Das Gate wäre dann in jedem Lauf rot, denn 1
  Tick kommt ungestört vor. Seit sie heimgehen, steht keiner länger als 48 Ticks; das
  prüfen die Tests in `lod0.rs` in jedem Tick.
- **Genau 2 s nach dem Abbruch heimgehen:** Dafür müsste der `Body` die Zeit des
  Stopps tragen, also mehr Zustand in Hash und Spielstand für einen seltenen Fall. Den
  Unterschied sieht man kaum.
- **Sofort heimgehen:** Fast jeder bekommt im nächsten Tick eine neue Aufgabe. Er
  kehrte dann erst um und gleich wieder zurück.

## Grenzen

- **Körper gehen weiter durcheinander hindurch,** auch durch Besetzte. Das ist im MVP
  gewollt.
- **Vor einem Slot** kann ein Ruhepunkt liegen, wie heute schon ein Standpunkt. Steht
  jemand am Slot, weicht der Untätige aus.
- **Der Spieler ist kein Hindernis.** Untätige weichen ihm nicht aus, sonst hinge der
  Zustand an seiner Pose.
- **Warten ohne Slot:** Wartet jemand nach einem Abbruch in einem neuen Task, der
  keinen Slot hat (etwa auf den Handwerker), ist er nicht untätig. Sein Körper bleibt
  dann auf der Kante stehen, bis der Task weitergeht. In den Messläufen kam das nicht
  vor.
- **Körper verschwindet statt heimzugehen:** Nach dem Abbruch zählt für die Stufe nur
  noch der Ort des Bewohners (0040). Liegt er in einem Haus ohne Fokus, wird der
  Bewohner im nächsten Tick abgestuft, auch wenn sein Körper vor dem Spieler auf der
  Straße steht. Mit künstlichen Abbrüchen und festem Fokus an vier Orten traf das 32
  von 755 Fällen, in 12 stand der Körper in einem anderen Ort als der Bewohner.
- **Zufällig auf dem Raster:** Strandet jemand genau auf einem Rasterpunkt neben
  seinem Standpunkt, aber hinter einem Möbel, gilt er als ruhend und bleibt dort. Die
  genaue Prüfung fragte bei jedem Takt das Netz. Von 33 415 Stellen auf allen Kanten
  traf es keine.
- **Voller Ort:** Wer keinen Platz findet, bleibt nah bei den anderen und sucht alle 48
  Ticks neu. In `mini` kam das im normalen Lauf nie vor.

## Folgen

- **Ergänzt 0037:** „geht zum Standpunkt“ heißt jetzt „geht zu einem freien
  Ruhepunkt“, und nach einem Abbruch bleibt nur stehen, wer gleich etwas Neues tut.
- Bildserien in `city_view` schlagen bei jedem Festhänger fehl.
- Aufnahmen für das M3-Gate erst mit diesem Stand machen, und die Serie
  `m3-lod0.txt` neu ansehen.
- Wer Möbel zur Laufzeit verrückt (nach dem MVP), bekommt das Versetzen schon mit,
  muss aber das Netz neu bauen.
