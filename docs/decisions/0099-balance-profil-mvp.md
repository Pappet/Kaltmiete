# 0099 – Balance-Profil „MVP“: das erste Haus nach sieben Tagen

- **Status:** vorgeschlagen, drei Punkte festgelegt (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgabe 5.6)
- **Ergänzt:** 0093 (Hauskauf, mit Messwerten zu Frage 5), 0060 (Szenario-Start)
- **Bezug:** 0048 (Balancing), 0051 (Speicherstand), 0064 (Gelegenheitsjobs), 0065 (Testspieler),
  0071 (Nachspielen), 0076 (Lohnbonus)

## Kontext

Mit der normalen Balance hat der Testspieler die 1.320 € für Haus C erst an Tag 36 oder 37. Wer den Teil als
Vermieter ausprobieren will, soll nach rund sieben Spieltagen so weit sein. Die normale Balance und alle
Hashes bleiben, wie sie sind.

## Entscheidung

### Was ein Profil ist

- `content/balance_<name>.ron` nennt nur, was anders ist als in `balance.ron`. Erlaubt sind das Startgeld
  (`player.balance`) und die fünf Beträge des Hauskaufs (`estate`). Ein weiterer Wert braucht eine Zeile in
  `BalanceProfile`.
- Ein Szenario wählt das Profil mit `balance: Some("mvp")`. `ScenarioDef::apply` setzt die Werte, wie es auch
  die anderen Überschreibungen setzt. Die Simulation weiß nichts davon.
- `--balance mvp` tut dasselbe auf der Kommandozeile, in `city_headless` und in `city_view`. In `city_view`
  bleibt es das Spiel mit Menü und Spielständen; ein Szenario hätte keine.
- `--validate` prüft jedes Profil, auch wenn kein Szenario es nutzt. Ein unbekannter Name ist ein Fehler und
  nennt die, die es gibt.

### Spielstände

- Der Stand trägt das Szenario und damit den Namen des Profils, das Protokoll auch. Beim Laden gilt
  das Profil des Stands, egal mit welcher Option das Programm läuft.
- Die Werte selbst stehen nicht im Stand. Ändert jemand `balance_mvp.ron`, ändert sich die Prüfsumme des
  Contents, und der Stand lädt mit den neuen Werten, wie bei `balance.ron`. Rate und Steuer eines
  gekauften Hauses stehen am Haus und bleiben.
- Ältere Stände laden ohne Profil. Wird ein Profil umbenannt oder gelöscht, lädt kein Stand mehr, der es
  nennt: Der Name ist Format.
- Die neue Datei ändert die Prüfsumme auch für normale Spiele, wie jede Änderung am Content. Alte Protokolle
  spielen danach nicht mehr nach.

### Der eine geänderte Wert

| Wert | normal | MVP | Grund |
| --- | ---: | ---: | --- |
| Anzahlung | 1.000 € | **0 €** | größter Teil von dem, was beim Kauf fällig ist |

Daraus folgt: **sofort fällig** sind 320 € statt 1.320 €, finanziert werden 4.000 € statt 3.000 €, also 40 statt
30 Raten zu 100 €. Kaufpreis, Nebenkosten, Rate, Grundsteuer, Miete, Lohn und Startgeld bleiben. Nach dem Kauf
rechnet das Haus deshalb Woche für Woche wie in der normalen Balance, und was man dort als Vermieter erlebt,
gilt für beide.

## Messung

Immer die Seeds 1 bis 8, vorher festgelegt. Szenario `balance_mvp_29_tage.ron`: ein neues Spiel im Autopilot,
Kauf am Montag, Tag 8, um 14:01 nach der Schicht.

**Womit er bis Ende Tag 8 Geld macht** (Seed 1, ohne Kauf): 250 € Startgeld, 212 € Lohn für vier Schichten,
140 € aus sieben Gelegenheitsjobs, 0,58 € Pfand; davon gehen 53 € für Essen und Trinken und 124,25 € Miete ab. Vor dem
Zahltag hat er 320 bis 329 €, danach 424 bis 436 €. 320 € liegen über dem Startgeld und unter dem Zahltag:
Ohne Arbeit gibt es kein Angebot, mit Arbeit an Tag 8 sicher.

| Seed | Angebot | Kauf | Kasse Tag 7 | nach dem Kauf | Tag 15 | Tag 29 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 1 | Tag 5 | Tag 8 | 320 € | 106 € | 499 € | 1.252 € |
| 2 | Tag 5 | Tag 8 | 323 € | 91 € | 477 € | 1.255 € |
| 3 | Tag 5 | Tag 8 | 324 € | 109 € | 500 € | 1.261 € |
| 4 | Tag 5 | Tag 8 | 322 € | 107 € | 494 € | 1.273 € |
| 5 | Tag 5 | Tag 8 | 320 € | 105 € | 492 € | 1.263 € |
| 6 | Tag 5 | Tag 8 | 328 € | 96 € | 475 € | 1.255 € |
| 7 | Tag 5 | Tag 8 | 329 € | 116 € | 497 € | 1.271 € |
| 8 | Tag 5 | Tag 8 | 320 € | 106 € | 504 € | 1.288 € |

- **Frühestens** kauft er am Freitag, Tag 5, kurz vor Büroschluss: Um 14:00 reicht es auf keinem Seed, um
  16:00 auf allen. Dann hat er übers Wochenende nur 4 bis 34 €, am Montag nach Mieten, Rate und Steuer aber wieder
  rund 300 €.
- **Nur mit der Stelle,** ohne Gelegenheitsjobs und Pfand, hat er an Tag 8 erst 285 bis 296 €. Dann
  kommt das Angebot an Tag 15. Zwei Jobs in der ersten Woche genügen für Tag 8.
- **Bewohner:** keine Miete zu spät, keine Räumung, kein Auszug, kein Betrieb im Minus, niemand in Not (alle 14
  Erwartungen auf allen Seeds). Kleinste Haushaltskasse (363 bis 385 €), kleinste Kasse eines Betriebs
  (5.000 €) und kleinste Zufriedenheit sind dieselben wie im gleichen Lauf ohne Kauf. Die Geldmenge wächst je Woche um
  12.331 bis 12.460 € statt 12.360 bis 12.475 €.
- **Ohne Spieler** ändert das Profil keinen Hash.

**Schlechte Wochen** (Test `haus_traegt_sich_in_schlechten_wochen`, 43 Tage): Er hat nie eine Stelle und nie
Sozialleistung, die Mieter in C2 sind arbeitslos und im Rückstand, zwei Heizungen und ein Herd sind fast
verschlissen. Je nach Seed zahlt er bis zu 170 € Reparatur. Auf allen Seeds bleibt keine Rate und keine Steuer
offen; die Kasse fällt nach dem Kauf nie unter 40 € und steht an Tag 43 bei 592 bis 830 €. Ohne Nebenverdienst ginge
es nicht, siehe unten.

### Zu Notiz 0093, Frage 5: Zählen Mieteinnahmen gegen die Sozialleistung?

Mit Stelle ist die Frage ohne Belang: Der Lohn (265 €) liegt über der Schwelle von 150 €. Gemessen ist deshalb
ein Vermieter ohne Stelle, 57 Tage ab `hauskauf_29_tage.ron` (normale Balance, `no_openings`), einmal mit und einmal ohne Sozialleistung
(`no_benefit`). Ohne steht hier für „Miete zählt“, denn zwei Mieter bringen nach Rate und Steuer 168 €.

| je Woche, Tage 9 bis 50 | Überschuss (Seeds 1–8) | Kasse Tag 56 |
| --- | ---: | ---: |
| mit Stelle, ohne Sozialleistung | 368 bis 387 € | 2.728 bis 2.855 € |
| ohne Stelle, Miete zählt nicht (heute) | 247 bis 255 € | 1.976 bis 2.015 € |
| ohne Stelle, Miete zählt | 98 bis 105 € | 909 bis 977 € |

Darin stecken 120 € aus Gelegenheitsjobs und rund 30 € Pfand. Ohne jede Arbeit blieben heute rund 100 € übrig, mit Anrechnung
fehlten rund 50 €, solange die Raten laufen. Keiner der Läufe hatte je eine offene Rate.

So war es, bevor die Regel stand; was sie wirklich ergibt, folgt.

### Miete zählt als Einkommen

**Festgelegt (Peter, 2027-01-01):** Was von den Mieten nach Nebenkosten, Grundsteuer und Rate übrig bleibt, zählt gegen
die Sozialleistung (`player::house_income`).

- **Zeitraum:** seit dem letzten Zahltag, wie beim Lohn. Montags um 08:00 kommt zuerst die Sozialleistung, dann kommen
  die Mieten, dann Steuer und Rate. Die Mieten vom selben Morgen zählen deshalb am nächsten Montag, und jede
  genau einmal. Am ersten Zahltag nach dem Kauf gibt es noch die ganze Leistung, nach einer
  Rückgabe des Hauses zählt dessen letzte Woche noch einmal.
- **Gezählt wird, was gebucht ist:** eingegangene Miete, auch nachgezahlte Rückstände, und nur gezahlte
  Raten und Steuern. Kaution, Kaufpreis, Nebenkosten des Kaufs und Reparaturen zählen nicht. Lohn und
  Gelegenheitsjobs zählen wie bisher.
- **Nie negativ:** Ein Minus gilt als 0 und wandert nicht in die nächste Woche.
- **Fällt ein Mieter aus,** bleiben 24 € statt 168 €, und am Montag danach kommen 126 € Leistung.
- **Post:** „Keine Sozialleistung“ oder der kleinere Betrag, dazu was von den Mieten blieb (Nachrichtenart 40). Mit
  Stelle ändert sich nichts, dann kommt auch keine Post. Den Zeitraffer hält sie nicht an.
- **Zustand:** ein Betrag am Rückblick im `Ledger`, im Hash nur, wenn er nicht 0 ist. Ohne Spieler und ohne Haus
  bleibt jeder Hash gleich. Ältere Stände laden mit 0, dort gibt es einmal die ganze Leistung.

**Gemessen** (Test `leistung`, 57 Tage, Seeds 1 bis 8, nie eine Stelle, mit Sozialleistung; im Haus ist alles normal, oder die
Mieter in C2 sind arbeitslos und im Rückstand, oder Heizung, Herd und Hahn in C1 und C2 sind fast verschlissen):

| | Überschuss je Woche, Tage 9 bis 50 | kleinste Kasse nach dem ersten Zahltag | offene Rate |
| --- | ---: | ---: | --- |
| normal, mit Nebenjobs | 100 bis 104 € | 436 € | nie |
| normal, Mieter im Rückstand | 139 bis 157 € | 262 € | nie |
| normal, verschlissen | 51 bis 72 € | 153 € | nie |
| MVP, mit Nebenjobs | 121 bis 132 € | 261 € | nie |
| MVP, Mieter im Rückstand | 138 bis 156 € | 259 € | nie |
| MVP, verschlissen | 56 bis 99 € | 155 € | nie |
| normal, ohne jede Arbeit | −28 bis −23 € | 63 € | ja |

- **Mit Nebenjobs ist das Haus haltbar,** auch ohne Stelle. Die MVP-Läufe beginnen mit 500 €, damit es ohne Lohn an Tag 8 für den Kauf reicht.
- **Auch mit Reparaturen auf eigene Kosten** (Notiz 0097, der Autopilot beauftragt den Handwerker): In acht Wochen
  zahlt er 383 bis 553 € in der normalen Balance und 213 bis 395 € mit dem MVP-Profil. Der Überschuss sinkt um etwa
  ein Drittel bis die Hälfte, es bleibt aber jede Woche etwas übrig.
- **Ganz ohne Arbeit nicht:** Auf den Seeds 1 bis 4, auf 141 Tage verlängert, zehrt er das Geld vom Kauf auf, zahlt ab
  der fünften oder sechsten Woche nur noch Teile der Rate und verliert das Haus an Tag 64 oder 71. Seine Wohnung behält er.
- **Mieter im Rückstand** bringen ihm mehr, nicht weniger: Er bekommt den Rückstand von vor dem Kauf nachgezahlt und
  in der Woche nach dem Ausfall Sozialleistung.

*Nachtrag (2027-01-02):* Haus C startet seit Notiz 0106 abgenutzt, die Zahlen oben sind der Stand davor. Der Überschuss ist seitdem
kleiner, und ganz ohne Arbeit verliert er das Haus innerhalb von acht Wochen. Mit Nebenjobs hält er es weiter, auch in den
schlechten Wochen. Die neuen Werte stehen dort.

## Alternativen

- **Ganze `balance_mvp.ron` als Kopie:** Jede Änderung an `balance.ron` müsste zweimal geschehen.
- **Werte direkt im Szenario:** Jedes Szenario trüge sie selbst, und das neue Spiel bräuchte eine zweite Vorlage.
- **Startgeld 1.250 €:** auch nur ein Wert. Aber dann gibt es vor dem Kauf keine Geldsorgen, und nach
  rund fünf Gelegenheitsjobs reicht es schon, ganz ohne Stelle (gerechnet, nicht gemessen).
- **Mehr Lohn:** Für 1.320 € an Tag 8 müsste eine Schicht rund 280 € statt 53 € bringen. Das trägt die Bäckerei nicht.
- **Kleinerer Kaufpreis** (1.200 €, 25 % Anzahlung, 30 € Rate): drei Werte, und das Haus brächte je Woche 70 €
  mehr als in der normalen Balance. Was man dabei über das Vermieten lernt, gälte dort nicht.

## Vorläufig, Fragen an Peter

Alle drei Punkte hat Peter entschieden, gebaut sind sie so.

1. **Nur die Anzahlung fällt weg:** 0 € statt 1.000 €, alles andere wie normal. **Festgelegt (Peter, 2027-01-01).**
   Der Nachteil: Wer das Haus verliert, verliert nur 320 €, und abbezahlt ist es erst nach 40 statt 30 Wochen.
2. **Die Miete zählt gegen die Sozialleistung:** was nach Nebenkosten, Grundsteuer und Rate bleibt. **Festgelegt
   (Peter, 2027-01-01).** Umgesetzt, siehe oben.
3. **Für Tag 8 muss er nebenher jobben,** etwa zweimal. **Festgelegt (Peter, 2027-01-01).** Nur mit der Stelle
   fehlen an Tag 8 rund 30 €, dann ist es Tag 15. Mit 7 % Nebenkosten (280 €) ginge es ohne, aber mit Jobs hinge
   das Angebot schon an Tag 2 oder 3.

## Folgen

- Neue Eingabe `StandAt` in Szenarien: Sie stellt den Spieler in einen Raum, ohne Weg dorthin. Ohne sie ließe
  sich ein Kauf mitten im Lauf nicht als Szenario schreiben. Sobald der Autopilot kauft, können die drei
  Zeilen in `balance_mvp_29_tage.ron` weg; auch 5.7 nutzt sie (Notiz 0104).
- **5.7** setzt `balance: Some("mvp")` in seinem Szenario (Notiz 0104).
- Ändert sich, was der Testspieler in der ersten Woche verdient oder ausgibt, schlägt `balance_mvp` an: Zwischen
  der Kasse an Tag 8 und den 320 € liegen rund 105 €.
- **Nicht geprüft:** ein Durchgang von Hand in `city_view`. Der Testspieler geht nicht zum Büro, er wird
  hineingestellt.
