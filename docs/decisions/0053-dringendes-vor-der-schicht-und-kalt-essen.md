# 0053 – Dringendes vor der Schicht, kalt essen bei kaputtem Herd

- **Status:** vorgeschlagen, Schwelle 30 festgelegt, übrige Werte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-23
- **Phase:** 3 (Issues #134, #87, #111, #132; dazu #133 und #135)
- **Ergänzt:** 0013 und 0015 (Stunde vor dem Aufbruch), 0022 (Warten auf die
  Dusche), 0028 (Rückfall ohne Herd), 0039 (Wochenend-Test)

## Kontext

Vier Meldungen betreffen denselben Alltag: Bewohner gehen ungeduscht oder
hungrig in eine lange Schicht (#134, #87), und ein Haushalt ohne Herd hungert
über den Sonntag (#111). Auf den Seeds 1–36 war vorher kein Gate rot; die
Fehler zeigten sich nur, wenn die Würfe anders fielen.

Peters Festlegung vom 2026-12-23 gilt: Am Schlaf ändert sich nichts (#159).

**Sonde.** `mini_7_tage` und `maengel_14_tage`, je 14 Tage, Seeds 1–100, mit
Entscheidungsprotokoll. Vier Ursachen, jede an einzelnen Morgen nachverfolgt:

1. **Belegter Herd.** Kocht ein Mitbewohner, ist `food.cook` kein Kandidat. Der
   Hungrige geht 10–60 min in den Leerlauf und verpasst, dass der Herd frei
   wird. Beispiel Seed 10, Tag 4, Pendler aus `a_flat_1`: Leerlauf ab 06:52,
   Herd frei ab 06:54, geweckt um 07:34 zum Aufbruch, Hunger 16. Das gezielte
   Warten aus Notiz 0022 gibt es nur für die Dusche.
2. **Verpasster Wecker.** Wer kurz vor dem Wecker schon wach ist, liegt im
   harten Schlafblock untätig wach. Der Leerlauf endete am Blockwechsel, nicht
   am Wecker. Beispiel Seed 60, Tag 8: untätig 06:16–07:09, Aufbruch 07:39,
   keine Dusche.
3. **Würfe.** Die gewichtete Wahl zieht Nebensachen vor, bis die Zeit fehlt.
   Beispiel Seed 49, Tag 11, Durst 19: erst Kochen, dann Dusche, dann Toilette;
   Wasser gab es nicht mehr. Der Pendler lag bis 10:30 unter Durst 10. Das
   Muster der Seeds 14 und 17 aus #134 ist dasselbe.
4. **Hygiene im Schlaf (#87)** fängt die Notdusche aus Notiz 0022 (Nachtrag)
   schon ab: In 200 Läufen lag niemand länger als 60 min am Stück unter 10.
   Offen war nur der Auslöser, die verpasste Morgendusche.

## Entscheidung

**1. Vorrang vor dem Aufbruch (#134, #87).** In der Stunde vor dem Aufbruch
(vom Wecker bis zum Aufbruch, Notizen 0013 und 0015) zählt nur, was einem
Bedürfnis unter `pre_shift_floor` = 30 abhilft, solange es so etwas gibt.

- Beide Schwellen stehen seit Notiz 0048 in `balance.ron`, Abschnitt `decision`.
- Es gilt für Hunger, Durst, Blase und Hygiene. Unter mehreren entscheidet
  weiter der gewichtete Wurf.
- „Abhelfen“ heißt: mindestens `pre_shift_min_gain` = 30 Punkte Gewinn. Dusche,
  jede Mahlzeit, Wasser und Toilette zählen, Händewaschen (+15) nicht. Ohne
  diese Bedingung wuschen sich Wartende ein Drittel öfter die Hände.
- Fehlt etwas Dringendes, ist die Abhilfe aber belegt, beginnt niemand
  Freizeit. Zum Wecker sind es genau 60 min bis zum Aufbruch, Fernsehen (bis
  60 min) passte also noch und kostete die Dusche. Gefunden im 56-Tage-Lauf.
- Rufe sind nicht betroffen, sie gibt es nur im harten Arbeitsblock.

**2. Wiedervorlage vor dem Aufbruch (#134).** Wer in dieser Stunde untätig ist,
obwohl eines dieser Bedürfnisse spürbar ist (`min_occasion_urgency`, Notiz
0017), sieht nach `PRE_SHIFT_RECHECK_TICKS` = 5 min wieder nach. Vorbild ist die
Wiedervorlage aus Notiz 0032 (E11): erst ziehen, dann deckeln.

- Mit der engeren Schwelle 30 blieb ein Lauf rot (`ohne_geld_14_tage` Seed 30):
  Die Toilette war um 06:34 belegt, der Handwerker fuhr in der
  Samstags-Halbschicht dafür nach Hause und kam auf 89 % Schichtzeit.

**3. Untätige wachen mit dem Wecker auf (#87).** Wer im harten Schlafblock wach
und untätig ist, wird zum Wecker geweckt; dann beginnt die Morgenroutine. Das
betrifft nur Wache, kein Schlaf endet früher.

**4. Kalt essen bei kaputtem Herd (#111, Option a).** Neue Interaktion
`stove.eat_cold` und Task `food.eat_cold` (Zutat aus dem Kühlschrank, dann
essen). Bedingung ist `ObjectFlag("broken")` am Herd.

- Hunger +35 statt +65, Komfort −5, 5–12 min. Eine Zutat wie beim Kochen.
- Reiner Content, kein Code. Bei heilem Herd ist es nie Kandidat, deshalb
  bleibt `mini_7_tage` byte-gleich.
- Der abgenutzte Herd in `c_flat_2` steht wieder in `maengel_14_tage`.

**5. Die 72-h-Grenze bleibt (#132).** Der Ablauf ist nachverfolgt (unten), an
Reaktionszeit, Handwerkerplan und Grenze ändert sich nichts. Das entscheidet
Peter.

**6. Tests zu #133 und #135.** Die Kunden-Slot-Sperre prüft ein fester Aufbau
im ausgelieferten Content; der Seed-Test bleibt als Wächter über den ganzen
Ablauf. Der Kommentar im Szenario nennt jetzt 34 von 36 Seeds.

## Alternativen

- **Höhere Gewichte oder ein Bonus** für Dusche und Essen: verschiebt nur die
  Anteile im Wurf. Ein Bonus, der die anderen unter die Hälfte des Besten
  drückt, ist ein Filter über einen Umweg.
- **Schwelle 25, 40 oder 50 statt 30** (36 bzw. 72 Seeds): 25 lässt mehr
  Hungrige durch. 40 und 50 bringen nicht weniger Schichten mit Hunger unter 20
  und greifen an mehr Morgen ein.
- **Abhilfe am halben Fehlbetrag messen:** war die erste Fassung. Kaltes Essen
  (+35) galt damit nie als Abhilfe, und Personalessen (+45) verlor den Vorrang
  gerade unter Hunger 10. Das Review hat es gefunden.
- **Kürzerer Leerlauf für alle am Morgen** hat Notiz 0022 verworfen, weil er
  jeden Untätigen öfter weckt. Hier trifft er nur, wer in der Stunde vor dem
  Aufbruch noch etwas braucht; gemessen sind es 0,4 % mehr Schritte.
- **Genau warten, bis der Herd frei ist** (wie bei der Dusche): Die Schätzung
  zusammengesetzter Tasks kannte den Belegten damals nicht. Der Umbau wäre hier
  größer gewesen; #190 hat ihn nachgeholt, auch für Reservierungen (Notiz 0022,
  Nachtrag). Läden vor der Öffnung deckt er nicht ab.
- **Kalt essen auch vor der Schicht**, wenn der Herd zu spät frei wird: möglich,
  aber es blieben nur noch 8 von 11 000 Pendlerschichten mit Hunger unter 20.
- **#111, Option b) Notunterkunft oder Tafel:** Die Tafel hat sonntags zu, in
  der Notunterkunft gibt es kein Essen. **Option c) Notkauf am Kiosk:** Der
  Kiosk hat sonntags auch zu.

## Folgen

Alle Werte vergleichen `main` 23a9691 (nach #185) mit diesem Stand.

**Schichtbeginn** (`mini`, 14 Tage, Seeds 1–100):

| Größe | vorher | nachher |
| --- | ---: | ---: |
| Pendlerschichten mit Hunger unter 20 (von 11 000) | 51 | 8 |
| Mittlerer Hunger der Pendler zu Schichtbeginn | 86,3 | 90,0 |
| Pendlerschichten ohne Dusche in den 5 h davor | 0,3 % | 0,1 % |
| Schlaf je Bewohner und Tag | 14,709 h | 14,716 h |

In `maengel_14_tage` (gleiche Seeds, nachher mit Herd) fallen die Schichten mit
Hunger unter 20 von 41 auf 11.

**56 Tage** (`mini`, Seeds 1–72): Vorher liegen zwei Pendler länger als 120 min
unter 10, auf Seed 24 bei Hygiene (470 min) und auf Seed 62 bei Durst (540 min).
Nachher keiner. Schichten mit Hunger unter 20: 102 → 27 von 31 680. Auf dem
Stand von #190 (4d7780c) waren es die Seeds 55 und 65 aus dem Issue, nachher
ebenfalls keiner. Im Tick des Freiwerdens aufzuwachen
und das Warten von Bewohnern ohne Schicht kamen mit #190 dazu (Notiz 0022,
Nachtrag).

**Gates** (Release, Seeds 1–36, alle Szenarien; Minimum über Bewohner, Tage und
Seeds, vorher → nachher):

| Szenario | rote Läufe | Hunger | Durst | Hygiene | Energie |
| --- | --- | --- | --- | --- | --- |
| `mini_7_tage` | 0 → 0 | 10,0 → 12,3 | 9,8 → 11,9 | 6,8 → 7,8 | 19,5 → 19,3 |
| `maengel_7_tage` | 0 → 0 | 9,3 → 12,7 | 10,7 → 6,0 | 8,2 → 7,6 | 19,3 → 19,2 |
| `maengel_14_tage` (nachher mit Herd) | 0 → 0 | 8,8 → 7,2 | 1,9 → 7,8 | 5,2 → 8,3 | 18,7 → 16,5 |
| `ohne_geld_14_tage` | 1 → 0 | 4,3 → 7,4 | 6,9 → 5,9 | 4,4 → 7,5 | 17,8 → 17,8 |
| `heizung_reparatur` | 0 → 0 | 10,0 → 15,1 | 13,5 → 12,7 | 11,5 → 10,9 | 16,4 → 16,4 |
| `last_300` | 0 → 0 | 4,0 → 3,9 | 0,0 → 0,0 | 4,1 → 6,8 | 11,8 → 15,2 |
| `lod0_3_tage` | 0 → 0 | 10,0 → 12,3 | 9,8 → 12,7 | 10,5 → 10,5 | 20,3 → 20,1 |
| `baeckerei_ohne_personal` | 36 → 36, gewollt | 10,0 → 6,0 | 12,9 → 12,9 | 10,7 → 11,1 | 21,5 → 20,9 |

- Vorher rot ist `ohne_geld_14_tage` Seed 19: Der Handwerker kommt in der
  Samstags-Halbschicht nur auf 90 % Schichtzeit.
- Ein Minimum ist der tiefste Punkt eines einzelnen Bewohners und schwankt mit
  den Würfen.
- Die Simulation macht in `mini_7_tage` 0,4 % mehr Schritte.

**Kalt essen.** `maengel_14_tage` mit abgenutztem Herd, Seeds 1–36: 12
Herdausfälle. Ohne die neue Regel sind Seed 4 und Seed 15 rot (Hunger), mit ihr
keiner. Dazu 108 erzwungene Ausfälle am Freitag (Seeds 1–36, Herd in `c_flat_1`
und `c_flat_2` um 10:30, Hahn in `c_flat_2` um 11:00): keine Erwartung verletzt.

**Wochenende und 72 h (#132).** Aus denselben 108 Läufen, „sparsam“:

| Abschnitt (Herd `c_flat_2`) | kürzester | Median | längster |
| --- | ---: | ---: | ---: |
| Meldung bis Auftrag (24 h Reaktion) | 24,0 h | 24,1 h | 24,1 h |
| Auftrag bis Zuteilung am Montag | 44,2 h | 44,8 h | 45,1 h |
| Zuteilung bis Aufbruch (Bereitschaft endet) | 12 min | 25 min | 58 min |
| Aufbruch bis repariert (Weg und Arbeit) | 72 min | 85 min | 100 min |
| **Summe** | | **70,5 h** | **71,4 h** |

Gemessen vor #185. Danach sind es höchstens 71,1 h.

- 68 der 71 Stunden sind Warten. Weg und Reihenfolge ändern daran fast nichts.
- Mit dem Herd in `c_flat_1` sind es höchstens 71,2 h, mit dem Hahn
  70,1 h (nach #185).
- **Zwei Herde am selben Freitag** reißen die Grenze: Auf 10 von 12 Seeds kommt
  der zweite Auftrag zu spät, höchstens nach 73,4 h. In `maengel_14_tage` trat das auf
  den Seeds 1–36 nicht auf.
- Mit 20 h statt 24 h Reaktion käme ein Mangel von Freitag 10:30 noch am Samstag
  dran. Der schlimmste gemessene Fall läge dann bei 66,9 h, auch mit zwei Herden.

**Tagesabläufe und Hashes** ändern sich, siehe Snapshots im Pull Request. Vier
Tests in `city_scene` und `city_headless`, die am Dienstagmorgen des Bäckers
hingen, sind angepasst.

**Grenzen:**

- Der Vorrang gilt nur in der Stunde vor dem Aufbruch. Am Nachmittag kann
  Fernsehen weiter gegen Durst 9 gewinnen (gesehen vor #185 in
  `maengel_7_tage` Seed 10, Tag 4). Für Durst unter 15 behoben mit #203
  (Notiz 0022, letzter Nachtrag).
- Wird der Herd erst 25 min vor dem Aufbruch frei, passt Kochen (bis 30 min)
  nicht mehr.
- Kalt gegessen wird am Slot, an dem auch repariert wird. Isst gerade jemand,
  wenn der Handwerker seinen Auftrag wählt, nimmt er noch eine Bereitschaft;
  im nachgestellten Fall kam die Reparatur 35 min später.
- `verbrauch_quelle` zählt kalt gegessene Zutaten als „gekocht“.

## Fragen an Peter

1. **Schwelle 30 für den Vorrang:** bleibt. **Festgelegt (Peter, 2027-01-01).**
2. **Kalt essen: +35 Hunger und −5 Komfort?** Vorläufig ja.
3. **„Sparsam“ von 24 h auf 20 h?** Empfehlung: ja, das schafft rund 5 h Abstand,
   auch bei zwei Mängeln. Nicht gebaut, denn die 24 h sind festgelegt (O3).
   *Nachtrag (#132):* **Festgelegt (Peter, 2027-01-01):** 20 h, gebaut. Gemessen mit 24 und mit 20 h:

   | Größte Zeit von Meldung bis Reparatur, Seeds 1–36 | 24 h | 20 h |
   | --- | ---: | ---: |
   | ein Herd (`c_flat_2`), Ausfall Freitag 10:30 | 71,4 h | 23,4 h |
   | ein Herd, Freitag 14:30 | 67,2 h | 67,2 h |
   | zwei Herde in Haus C, Freitag 10:30 | 73,5 h | 70,7 h |
   | … Seeds über 72 h | 27 | keiner |
   | zwei Herde in Haus C, Freitag 14:30 | 69,4 h | 69,4 h |

   - **Der Abstand ist kleiner als geschätzt.** Der Handwerker beginnt samstags bis 10:30 einen Herd. Dauert
     der erste länger, wartet der zweite bis Montag.
   - **Es bleibt eine Lücke am frühen Freitag:** Fallen zwei Herde zwischen 07:00 und 09:00 aus, kommt der
     zweite in 12 von 360 Läufen erst nach mehr als 72 h, höchstens nach 74,9 h. Ab 08:00 hilft die neue Regel
     (zwei Herde in Haus C: 4 statt 52 von 108 Läufen), davor nicht: Dann ist die Frist auch mit 24 h schon vor
     der Samstagsschicht um. **Festgelegt (Peter, 2027-01-01):** Das bleibt so, die 72 h und der Samstag des
     Handwerkers auch.
   - **`mini_56_tage_gebraucht`**, Seeds 1–72: rot sind 2 statt 4 Seeds, 6 und 43 statt 6, 27, 43 und 52. Dort
     sind es drei Reparaturen für einen Samstag, der Höchstwert bleibt bei 74,4 h. Der Median bleibt bei 26,9 h.
     Geldmenge je Woche unverändert 11.295 bis 12.391 €, kein Auszug, keine Räumung.
   - `mini_7_tage`, `maengel_14_tage` (je Seeds 1–36) und `mini_56_tage` (Seeds 1–72) sind wie vorher auf allen
     Seeds grün.

   Test: `two_stoves_on_one_friday_within_72_hours` (Freitag 10:30 und 14:30).
4. **Soll Dringendes auch nach Feierabend sicher vorgehen?** Empfehlung: eigenes
   Issue, zusammen mit dem Abend aus #159.
