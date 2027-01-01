# Checkliste für den Spieltest

Zwei Arten von Punkten, geordnet nach dem Ablauf und dem Ort, an dem man gerade steht:

- **Kästchen** müssen gespielt werden (Issue #176, offene [P]-Punkte aus M3 und M4).
- **Striche** sieht man nebenbei mit an. Es sind vorläufige Punkte aus den Notizen: Gebaut ist jeweils die
  Empfehlung, und ohne Antwort bleibt es vorläufig dabei. Gefällt etwas nicht, genügt „0067/5: nein, lieber …“
  im Protokoll.

**Verweise:** „0067/5“ ist Notiz 0067 in `docs/decisions/`, Frage 5. Ohne Zahl dahinter steht der Punkt im
Text der Notiz. „#171“ ist ein Issue.

**Nicht enthalten** sind vorläufige Punkte, die man beim Spielen nicht sieht, etwa zu Balancing, Erkältung,
Monitor und Technik (Notizen 0045 bis 0049, 0071, 0072, 0088).

## 0. Kein Befund

Das ist bekannt oder so gewollt:

- Abends schlafen fast alle Bewohner. Zurückgestellt (Peter, 2026-12-23, #159).
- Am ersten Morgen ist Durst rot (0060/1).
- Den eigenen Körper sieht man nicht, im Beobachter nur im Autopilot (`docs/compat.md`).
- Ab 20× stehen Figuren in festen Posen und gleiten, bei 120× und „Max“ fährt keine Tram (0054, 0087/7).
- Was jemand ablegt, kann in Kulisse stecken, etwa in der Telefonzelle, aber nicht in Möbeln, Türen oder Treppen (0092/5).
- „Abgeschlossen“, obwohl das Türblatt noch offen steht, weil gerade jemand hindurchging (0043/1).
- Mit `--scenario`, `--fp` oder `--beobachter` gibt es weder Menü noch Spielstände (0074).

## 1. Tag 1, Montag: von Hand

### Menü und Beginn

- [ ] Neues Spiel mit dem Namen „Test“ beginnt um 07:00 in der Bruchbude (Kriterium 1, #163).
- Das Programm beginnt mit dem Menü statt gleich im Spiel (0074/7); alles nur mit Tasten (0074/14).
- Kein Einschwingen vor dem Start, erste Miete nach einer Woche (0060/9).

### Bruchbude

- [ ] Wasser trinken, Zutat aus dem Kühlschrank holen, kochen, Toilette.
- [ ] Licht am Schalter und Türen mit `E` bedienen.
- [ ] Den ganzen Tag nur mit Anzeige und Fadenkreuz spielen, ohne `F7` (#165).
- Anzeige: fünf Balken statt Zahlen, ab wann gelb und rot (0057/12, 0057/13). Stören Bodentexte oder Kästen?
- Metallbett (0086/1), nackte Birne (0085/4), kahle Einrichtung mit Koffer und Karton (0083).
- Kein Waschtisch im Bad und eine fast leere Küche (0090/2).
- Ein Schalter je Raum (0068/3). Das Licht ist beim Einzug an (0068/4).
- Die Wohnungstür bleibt offen, wenn man sie offen lässt (0068/9), ohne Folgen (0068/13).
- Man sieht nicht, dass die Dusche fehlt: Findet man den Waschraum im Gemeindezentrum (0067/7)?

### Treppenhaus und Keller, Haus A

- [ ] Alle Treppen hinauf und in den Keller, auch rennend, ohne hängen zu bleiben (Kriterium 1).
- Zeitlicht statt Schalter (0068/1). Rennend muss man vor Türen kurz warten (0068/12).
- Fremde Wohnungen sind zu, dort steht „Abgeschlossen“ (0043/1).
- Irina Schulz, die Flaschensammlerin, wohnt nebenan. Begegnet man ihr (0081/17)?

### Straße und Höfe

- [ ] Zu Fuß über die Straße, beide Höfe, zur Haltestelle, ohne hängen zu bleiben (Kriterium 1).
- Durch Kleines am Boden läuft man hindurch, ebenso durch einen Bierkasten (0089/5).
- Straßenenden, Zäune, Laternen, Autos: Aussehen in Ordnung (#276, #295)? Papierkorb an allen sechs Stellen
  (0086/2).
- **Tram:** alle fünf Minuten im Berufsverkehr, sonst alle 20 (0087/1). Wartende stehen bis zu 17, Angekommene
  bis zu 22 Sekunden an der Haltestelle (0087/2, 0087/3). Einmal ins Gleis stellen: Sie schiebt einen zur
  Seite (0087/4). Viadukt und Trittschutz an den Straßenenden (0087/5, 0087/6). Beste Zeit: 07:00 bis 08:45.
- Die Straßen sind fast leer von Flaschen. Zu sauber (0081/18)?
- Bewohner spazieren und stehen herum, höchstens zwei je Ort (0067/1, 0067/2).

### Bäckerei (07:00 bis 13:00)

- [ ] **Einkauf mit Abbruch:** Ware nehmen, zurücklegen mit `F`. Noch einmal nehmen und in der Schlange oder
  beim Bezahlen abbrechen. Noch einmal nehmen und den Laden verlassen. Danach ist die Tasche leer und die
  Kasse unverändert (Kriterium 3).
- [ ] Ganz bezahlen und am Stehtisch essen.
- [ ] An der Theke bewerben: `Q`, dann `E`. Die Zusage kommt ins Postfach (Kriterium 4).
- Der Takt geht beim Anstehen auf 1×, nach 30 Sekunden ohne Regung ist der Platz weg (0050/8,
  `docs/compat.md`).
- Ein Stück je Griff ins Regal: zu viele Klicks (0050/10)?
- Bäcker mit Mütze, auch in der Pause (0079/3). Röhren an der Decke, kühl im warmen Raumlicht (0085/5).
- Backofen und Kassen leuchten immer (0055/2). Ladentüren gehen von selbst auf, mit Klinke (0055/10).

### Gemeindezentrum und Kistenjob

- [ ] Schwarzes Brett finden, den Kistenjob annehmen, sechs Kisten ins Lager des Kiosks tragen. Mit der
  letzten kommen 20 € (#170).
- Ist ohne Erklärung klar, wohin die Kisten müssen (#170)? Dauert es zu lang, lohnt es sich (0064/1, 0064/2)?
- Waschraum: duschen, denn die Bruchbude hat keine Dusche (0067/7).

### Kiosk (08:00 bis 18:00): die Handprobe Pfand

Auf der Straße liegt oft nichts. Sicher geht es so: zwei Limonaden kaufen und am Stehtisch austrinken, die
leeren Flaschen bleiben in der Tasche.

- [ ] **Ablegen:** `V` halten zeigt die Stelle, loslassen legt ab.
- [ ] **Aufheben:** ansehen, `E`.
- [ ] **Wegwerfen:** `I`, mit `Q` die Zeile wählen, `E`. Einmal auch in einen Mülleimer legen und ihn
  durchsuchen.
- [ ] **Abgeben** am Pfandautomaten. Der Betrag steht in der Bildmitte und stimmt: 0,25 € je Limonade
  (Kriterium 7).
- [ ] Der Automat ist ohne Suchen zu finden, und draußen waren irgendwo Flaschen zu sehen (#127).
- [ ] Aufheben, Ablegen und Tragen fühlen sich direkt an (#177).
- Tasten `I`, `C`, `V` (0089/6, 0089/7). Trifft man eine Flasche leicht (0089/1)?
- Aufgehobenes verschwindet in der Tasche, solange Platz ist (0089/8). Die Lage in der Hand zeigt ein
  Werkzeug, das nicht in die Tasche passt (0089/14, 0081/6).
- Ablegen: Weite 1,6 m, Fall in 0,3 s, Abstand zu Möbeln und Türen (0089/9, 0089/10, 0081/3). Keine Meldung
  danach (0089/13).
- Alles steht aufrecht, leere Flaschen sehen aus wie volle (0089/2, 0089/4).
- Die Auszahlung steht nicht im Postfach (0081/4).

### Abend und Nacht

- [ ] Mit `R` bis zu einer Uhrzeit warten, dann am Bett mit Wecker schlafen. Jedes Ende nennt seinen Grund
  (Kriterium 5).
- [ ] Der Autosave um 04:00 ruckelt nicht spürbar (#172).
- [ ] Der Tagesrückblick beim Aufwachen ist in zehn Sekunden verstanden und stört nicht (#174).
- Rote Bedürfnisse wecken auch nachts. Zu oft (0059/1)?
- Weckzeit 07:00, mit Arbeit eine Stunde vor der Schicht (0059/3). Warten beginnt mit 20× (0059/10).
- Rückblick: ganze Seite, 0,6 s Sperre, Geld steht zweimal da (0062/2, 0062/3, 0062/8), frühestens 04:00
  (0066/6).
- Das Licht bleibt beim Schlafen an, bis man es ausmacht (0068/5).
- Straße bei Nacht: Laternen und Lampen (0085/3, #278). Bewohner gehen im Dunkeln durch ihr Wohnzimmer
  (0068/6).

## 2. Tag 2, Dienstag: eine Schicht von Hand

- [ ] Vor 07:00 zur Bäckerei, `E` an der Theke übernimmt die Kasse. **Mindestens zehn Kunden selbst
  kassieren** und bis 13:00 bleiben (Kriterium 4, #169).
- [ ] Zum Feierabend stehen Lohn und Bonus da: 53,00 € und bis zu 5,30 €.
- Tempo und Tasten an der Kasse (0061/4, 0066/3). Das Rückgeld steht da: zu leicht (0066/1)? Der Rest läuft
  mit 20× nach (0061/3).
- Mit `K` abgegebene Kunden drücken den Bonus (0076/4), die Zahl der Kunden zählt nicht (0076/5).
- Anwesend heißt im Betrieb, nicht an der Theke (0063/4). Der Zeitraffer hält vor und zu der Schicht
  (0063/11).
- **Lohnt sich die Arbeit?** Ab 150 € in der Woche fällt die Sozialleistung weg (0063/2).

Nachmittags:

- [ ] `F8`, weiterspielen, mit `F9` zurück. Dann Fenster schließen, starten, „Fortsetzen“: Ort, Kasse, Tür und
  Licht sind wie zuvor (#172).
- Liegen `F8`, `F9`, `F10` auf dem Notebook auf Helligkeit oder Ton (0074/1)?
- Nach dem Laden läuft das Spiel gleich los (0074/10).
- Kleine Reparatur, falls eine am Brett hängt: knien, Werkzeug, Lohn (0064/7).

## 3. Tag 3, Mittwoch: Autopilot

- [ ] Vor der Schicht `O`: Er geht hin und arbeitet (Kriterium 4).
- [ ] Mehrmals an- und ausschalten, unterwegs, an der Theke und im Bett: Nichts springt (#167).
- Die Kamera folgt nur dem Ort, umsehen bleibt frei (0058/8). `Tab` schaltet nichts um (0058/7).
- Wer ohne Stelle kurz einschaltet, hat danach vielleicht eine. Stört das (0065/3)?

Im Beobachter (`Tab`), während er arbeitet:

- Figuren bei 1×: Gehen, Hinsetzen, Liegen auf der Decke, Stehen vor dem Fernseher (0054, 0056/5).
- Hände an Theke, Regal und Wasserhahn, Knien beim Reparieren (0054, 0056/2).
- Gegenstände an Figuren: Helm, Wollmützen, Teller, Gabel, Getränke, Einkaufsroller, Haare durch Hüte (0079/4
  bis 0079/11, #279).
- Wohnungen: voll genug, Vorhänge, Essen auf Tischen als Kulisse (0083/1 bis 0083/3, #273, #274).
  Röhrenfernseher auf dem Boden, nur ohne Arbeit (0086/3, 0086/4).
- Küchen und Bäder: Waschtisch nur als Kulisse (0090/1), Spüle getrennt von Herd und Kühlschrank (0090/3),
  hoher Hängeschrank in B4, B6 und C2 (0090/4), Waschmaschine in 10 von 13 Bädern (0090/5), Essen und Geschirr
  kann man nicht nehmen (0090/6).
- Läden, Büro, Keller und Treppenhäuser (#275, #277).
- `F` folgt dem Bewohner unter der Maus, `V` senkt das Stockwerk: Geht das am Touchpad (`docs/compat.md`)?

- [ ] Schlafen und am **Donnerstag 07:00** aufwachen. Damit sind die drei Spieltage voll (Kriterium 11).

## 4. Nachschlag bis Montag, Tag 8

Lohn und Miete kommen erst dann. Mit `O`, `Tab` und `4` vergehen die vier Tage in wenigen Minuten.

- [ ] Montag 08:00: Lohn für beide Schichten, Miete 124,25 € abgebucht. Mit vier Schichten sind es rund 212 €,
  dazu der Bonus vom Dienstag (Kriterium 4).
- [ ] Lohn und Miete bemerkt man ohne Suchen (#165).
- Miete wird auch bei pünktlicher Zahlung gemeldet (0057/3). Post blendet sechs Sekunden ein (0057/18).

## 5. Startvorlagen

Ohne Spielstände. Wer einen Fehler festhalten will, hängt `--record replays/NAME.jsonl` an.

### Mangel melden

```text
cargo run --release -p city_view -- --scenario scenarios/start/kalte_wohnung.ron
```

- [ ] Mi 19:00, Heizung kaputt, erkältet. Mit `P` melden. Der Vermieter wartet einen Tag, dann kommt der
  Handwerker, und es wird warm (Kriterium 9). Mit Warten und Schlafen zu Freitagabend.
- Melden geht von überall (0057/1). Die Miete zeigt eine Minderung, „voraussichtlich“ (0057).

### Räumung und Rückweg

```text
cargo run --release -p city_view -- --scenario scenarios/start/tag_vor_der_raeumung.ron
```

- [ ] So 10:00, gekündigt, mit 40 €. Mo 08:00 kommt die Räumung. Danach Notunterkunft, Tafel (Di, Do, Sa 10:00
  bis 14:00), Karton mit den eigenen Sachen, Jobs am Brett: ohne Erklärung verständlich (Kriterium 8, #171)?
- [ ] Der Rückweg ist zu erkennen: Am Brett steht die alte Wohnung für 337,25 €. Ganz durchspielen dauert rund
  drei Wochen; mit `O` und dem Beobachter bei 120× geht es schnell.
- Eingabe im Postfach zahlt sofort, auch Teilbeträge (0070/3).
- In der ersten Nacht gibt es vielleicht nichts zu essen (0070/15). Karton 10 € (0070/8).
- Mieten am Schwarzen Brett ohne Vermieter (0070/11). Spaß und Gesellschaft bleiben lange leer (0070/16).

### Eigenes Haus vermieten

```text
cargo run --release -p city_view -- --scenario scenarios/start/eigenes_haus.ron
```

- [ ] Di 09:45 vor Haus C, das gerade gekauft ist. Mit `M` und Eingabe C3 inserieren, um 10:00 kommen die ersten
  Bewerber. Vergleichen, zusagen (Eingabe, dann `J`), am Montag um 18:00 zieht jemand ein. Mit Warten und
  Schlafen oder `O` geht es schnell.
- Eigener Kasten statt im Postfach (0098/10). Eingabe fragt, `J` bestätigt (0098/11). Wörter für das Wesen (0098/12).
- Zahl der Bewerber und wie lange sie warten (0098/5, 0098/7). Meldet sich an einem Tag niemand, kommen am nächsten neue.
- So gewollt: Einzug nur montags, in C3 wohnt immer nur einer, und die Möbel stehen schon darin.

### Wenn noch Lust ist

| Vorlage in `scenarios/start/` | Wozu |
| --- | --- |
| `kasse_uebernehmen.ron` | viel Kundschaft im Kiosk am Samstag (0061/9) |
| `kasse_mit_schlange.ron` | anstehen hinter anderen, nach acht Sekunden ist es vorbei (0060/5) |
| `kistenjob.ron` | Kisten und eine Reparatur in B5 zugleich (#170) |
| `zahltag.ron` | Lohn und Miete in fünf Minuten, danach Rückblick (#174) |

Auszug mit Koffer, ohne Spieler (0080/1 bis 0080/7, #206): Am Tag 19 um 08:00 geht ein Haushalt aus Haus C zur
Haltestelle.

```text
cargo run --release -p city_view -- --scenario scenarios/vernachlaessigter_mangel.ron --day 19 --at 07:58 --scale 1
```

## 6. Fünf Bewohner im Monitor (Kriterium 2)

Der Monitor rechnet sein eigenes Viertel und liest keine Spielstände. Verglichen wird deshalb das Viertel
**ohne Spieler**, in beiden Fenstern mit Seed 1:

```text
cargo run --release -p city_view -- --beobachter --day 2 --at 09:00 --scale 5
cargo run --release -p city_monitor -- --day 2 --at 09:00 --search bäcker
```

In der Ansicht `F` über dem Bewohner, im Monitor auf dieselbe Uhrzeit springen. Bei 5× und schneller zeigen
beide dasselbe; bei 1× gehen Bewohner nahe der Kamera echte Wege und kommen etwas früher oder später an.

- [ ] Fünf Bewohner mit verschiedenen Rollen, Vorschlag: `bäcker`, `pendler`, `rentner`, `handwerker`,
  `flaschensammler`. Je einer: Beschriftung passt zur Tätigkeit, der Tag passt zum Plan, und drei beliebige
  Entscheidungen sind aus Kandidaten und Teilscores verständlich (#16).

Die Entscheidungen des Spielers zeigt der Monitor nur im Autopilot und nur in einem Szenario, nicht im eigenen
Spiel. Er heißt dort `agent#…`, und in seinem Steckbrief steht „Autopilot seit …“:

```text
cargo run --release -p city_monitor -- --scenario scenarios/testspieler.ron --day 2 --at 14:00 --search aushilfe
```

- [ ] Auch seine Entscheidungen sind verständlich (#167).

Auf dem Windows-PC dazu, offen aus M2 (#60):

- [ ] `heizungsausfall`: Ausfall, Auskühlung, Meldung, Erkältung, Reparatur sind nacheinander zu sehen.
- [ ] `zahlungsunfaehiger_mieter`: Mahnstufen bis zur Räumung sind zu sehen.

```text
cargo run --release -p city_monitor -- --scenario scenarios/heizungsausfall.ron --day 3 --at 12:00 --unit mini/c_flat_1
cargo run --release -p city_monitor -- --scenario scenarios/zahlungsunfaehiger_mieter.ron --day 16 --at 12:00 --tab vertraege
```

## 7. Bildrate (Kriterium 12)

Auf dem Windows-PC mit der RTX 3060. Netzteil, andere Programme zu, Bildschirmsperre aus, dann sechs Minuten
nichts anfassen. Die Tabelle liegt danach in `reports/`.

```text
cargo build --release -p city_view --features lod0-hook
cargo run --release -p city_view --features lod0-hook -- --messen
```

- [ ] Vier Gate-Szenen gültig gemessen, Mittel mindestens 60, 1-%-Tief mindestens 55.
- [ ] Eine Spielszene mit Anzeige: im Spiel `F7`, zehn Sekunden durch das Treppenhaus gehen, Mittel und
  1-%-Tief notieren. Das Spiel hängt am Bildtakt des Monitors, mehr als dessen Hertz steht dort nicht.
- [ ] Dieselbe Messung am Notebook: Seit der letzten am 2026-12-31 (`docs/perf/m3.md`) sind Einrichtung,
  Lampen, Tram und lose Gegenstände dazugekommen, ohne Messung auf einer Grafikkarte (#270, #273 bis #278,
  #295, #300).
