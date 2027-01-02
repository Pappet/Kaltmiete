# 0047 – Zufriedenheit der Mieter, Mietminderung und Auszug

- **Status:** vorgeschlagen, zehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-24
- **Phase:** 2 (M2, Aufgabe 2.10, Issue #56)
- **Ergänzt:** 0019 (Rundung von Anteilen), 0023 (Zähler der kühlen Wachzeit), 0028
  (Mängel und Politik „nie“), 0031 (Vertrag, Mahnwesen, Auszug), 0051 (Speicherstand)

## Kontext

Ein vernachlässigter Mangel soll den Vermieter etwas kosten: erst Miete, dann den
Mieter. Der Projektplan („Mieterzufriedenheit“) nennt viele Einflüsse. Im MVP zählen
nur Mängel und Raumtemperatur. Bis M5 sind alle Vermieter NPCs.

Festgelegt sind durch Issue #56 und #61:

- **3:** Anteile werden kaufmännisch auf den Cent gerundet.
- **11:** Die Kaution deckt Rückstände, der Rest geht mit dem Haushalt („Wegzug“).
- **16:** Das Bett ist kein Pflichtobjekt.
- **17:** Der Meldetag ist Tag 1, gemindert wird ab Tag 3, tageweise und bei der nächsten
  Fälligkeit.
- **18:** Im Spätherbst gilt der Satz der Heizperiode, 40 %.

„Tag n“ zählt hier ab 0 (Tag 0 ist ein Montag); im Report ist das Tag n + 1.

## Entscheidung

Alle Zahlen stehen in `balance.ron`, Abschnitte `rent_reduction` und `satisfaction`.

### Zufriedenheit

Jeder laufende Mietvertrag hat einen Wert von 0 bis 100, gerechnet in Tausendsteln. Er
wird einmal am Tag zwischen 04:00 und 05:15 bewertet, gestaffelt wie der Verschleiß.
Drei Teilfaktoren (je 0–100) ergeben ein Ziel:

| Teilfaktor | Gewicht | Regel |
| --- | --- | --- |
| Pflichtobjekte (Heizung, Wasser, Herd) | 50 | Anteil der letzten 24 Stunden, in dem keines defekt war |
| Temperatur | 20 | bis 60 Minuten je Kopf wach unter 18 °C ohne Abzug, ab 120 Minuten 0 |
| Reaktionszeit | 20 | ältester gemeldeter Mangel, auch das Bett: bis 1 Tag ohne Abzug, ab 7 Tagen 0. Ein behobener zählt noch 7 Tage nach |

Der Wert läuft auf das Ziel zu, am Tag höchstens 12 nach unten und 6 nach oben. Er
beginnt bei 80. Der erste Morgen legt ihn nur an, bewertet wird ab dem zweiten.

- **Schlechtester Fall statt Anteil der Objekte.** Mit „zwei von drei funktionieren“ bliebe
  das Ziel über 50, und ein einzelner Mangel führte nie zum Auszug.
- **Der Kältezähler läuft in jedem Innenraum**, auch im Treppenhaus und am Arbeitsplatz.
  Allein drückt er den Wert höchstens auf 77,8.

### Mietminderung

- Ein gemeldeter Mangel an einem Pflichtobjekt mindert die Kaltmiete für jeden vollen
  Kalendertag ab dem dritten: Heizung 40 %, Wasser und Herd 20 %. Bei mehreren gilt der
  höchste Satz. Der Tag der Behebung zählt nicht.
- Die Fälligkeit verrechnet die sieben Kalendertage davor, frühestens ab Vertragsbeginn, und
  rundet **einmal**: eine volle Woche Heizung ist 57,60 € von 144 €, nicht siebenmal
  8,23 €.
- Fällig wird nur der geminderte Betrag. Wer ihn zahlt, ist pünktlich. Nebenkosten und
  alte Rückstände werden nicht gemindert, der Wohnkostenanteil sinkt mit.
- Es gibt keinen eigenen Zustand für die Minderung. Sie folgt aus den Zeiten der Mängel
  (`Defects`) und steht danach in der Belastung des Vertrags; beides ist im Hash.

### Kündigung und Auszug

- Nach **sieben Bewertungen in Folge unter 25** kündigt der Mieter. Sieben Tage später um
  08:00 zieht er über `rent::move_out` aus, wie bei der Räumung (Notiz 0031). *Nachtrag:* An dem
  Morgen bleibt er zu Hause und arbeitet nicht (Notiz 0080).
- **Wer zuerst kündigt, gilt.** Nach einer Kündigung des Mieters bleibt das Mahnwesen bei der
  zweiten Mahnung; Miete, Gebühr und Nachzahlung laufen weiter. Steht schon eine Räumung
  an, kündigt der Mieter nicht.
- Im Report zählen diese Fälle eigens (`kuendigungen_mieter`, `auszuege_mieter`), nicht in
  `kuendigungen` und `raeumungen`.

### Zustand

`Satisfaction` (Wert, Tage unter 25, letzter Stand des Kältezählers) steht im Hash und im
Speicherstand. Die Teilfaktoren (`SatisfactionDetails`) sind Debug-Daten für den Monitor
und nach dem Laden bis zum nächsten Morgen leer.

### Report, Erwartung, Szenarien

- Je Tag: Wert je Wohnung, Mittel, Minimum, Zahl und Summe der Minderungen, Kündigungen und
  Auszüge der Mieter. Die CSV schneidet auf eine Nachkommastelle ab, damit 24,96 nicht als
  25,0 erscheint.
- **`RentReduction(heating_percent, other_percent)`** zählt die Minderung jeder Fälligkeit
  selbst Tag für Tag nach. Sätze und Pflicht-Tags stehen in der Erwartung und in der
  Prüfung, nicht aus `balance.ron`: Eine Änderung dort fällt auf.
- **`vernachlaessigter_mangel`** und **`behobener_mangel`** (je 21 Tage): Heizung in `c_flat_1`
  ab Start kaputt, der Eigentümer repariert nie oder nach seiner normalen Politik.
- Der Release-Test `zufriedenheit` (Seeds 1–3) leitet Kündigungs- und Auszugstag aus der
  Wertereihe ab und rechnet mit einem möglichen Rückstand. Krankheit im Haushalt (#57) macht
  ihn so nicht ohne Grund rot. Beide Szenarien laufen ohne `RentOnTime`, weil Pendlern
  bei Krankheit Lohn fehlt.

## Messung

Release, mit main 6a89701 und damit mit Erkältungen (#57). Wiederholen:
`cargo test --release -p city_headless --test zufriedenheit messung -- --ignored --nocapture`

**`vernachlaessigter_mangel`, Seeds 1–12:** alle Erwartungen auf allen Seeds erfüllt, auch
„kritische Bedürfnisse“ und „Schichtzeit“; niemand ist erschöpft.

| | Seeds 1–12 |
| --- | --- |
| Wert an Tag 1 bis 7 | 68 · 56 · 44 · 32 · 20 · 8 · 0, überall gleich |
| unter 25 ab | Tag 5, ohne Unterbrechung |
| Kündigung, Auszug | Tag 11, Tag 18 (Freitag) 08:00 |
| Minderung | 41,14 € an Tag 7, 57,60 € an Tag 14 |
| Rückstand, Mahnstufe | im ganzen Lauf 0; die Kaution von 288 € kommt voll zurück |
| Erkältungen, Krankmeldungstage | 18–20 und 20–26 je Lauf |
| Lohnausfall | 1664–2048 € |
| „Wegzug“ | 1336,50–1406,40 € (ohne Erkältungen waren es 2769,94–2845,64 €) |
| kühle Minuten je Kopf an Tag 5 (nötig: mehr als 71) | 198–423 |
| kühle Minuten je Kopf an Tag 6 (nötig: mehr als 61) | 265–411 |

Nur an diesen zwei Tagen kann der Verlauf kippen. Wäre es an Tag 5 zu warm, läge der Wert
erst ab Tag 6 oder 7 unter 25. An Tag 6 risse die Zählung, und die Kündigung käme an Tag 13.
Ganz ohne Kälte gälte der Verlauf des Wasserhahns. Alle Fälle passen in die 21 Tage.

**`behobener_mangel`, Seeds 1–24:** alle Erwartungen erfüllt, keine Minderung, keine
Kündigung. Repariert wird 32,2 bis 33,1 Stunden nach der Meldung (Seeds 1–12). Die drei
Bewohner erkranken dort je einmal, der Handwerker nicht.

| | Tag 1 | Tag 2 (Minimum) | Tag 7 | ab Tag 9 |
| --- | --- | --- | --- | --- |
| Seeds 1–24 | 68,0 | 64,4–65,9 | 94,4–95,9 | 100 |

An Tag 2 fällt der Wert noch einmal, weil es am zweiten Tag länger als zwei Stunden kühl war
(155–218 Minuten je Kopf, Seeds 1–12). Ohne Erkältungen war das nur auf 3 von 24 Seeds so,
sonst lag das Minimum bei 68,0. Jetzt sind beide Pendler tags zuvor krankgemeldet und
sitzen in der kalten Wohnung.

**Andere Mängel in `c_flat_1`, nie repariert**, 28 Tage, Seeds 1–3, je Mangel überall gleich:

| Mangel | Wert | Folge |
| --- | --- | --- |
| Wasserhahn | 22,2 ab Tag 7 | Minderung 20,57 € und 28,80 €, Kündigung Tag 13, Auszug Tag 20 |
| Herd | 22,2 ab Tag 7 | wie der Wasserhahn |
| Bett | 77,7 ab Tag 7 | keine |

**Läufe ohne vernachlässigten Mangel:** nirgends eine Minderung, Kündigung oder ein Auszug
durch Mieter.

| Lauf | Seeds | Belastungen je Lauf | kleinster Wert nach Tag 3 |
| --- | --- | --- | --- |
| `mini`, 28 Tage | 1–5 | 39 | 100 |
| `mini_14_tage` | 1–3 | 26 | 100 |
| `ohne_geld_14_tage` | 1–3 | 13 | 100 |
| `zahlungsunfaehiger_mieter` | 1–3 | 51 | 100 |
| `maengel_14_tage` | 1–3 | 13 | 73,4 |
| `heizungsausfall`, 9 Tage | 1–3 | 13 | 76,5 |
| `last_300` | 1 | 130 | 100 |

Die 73,4 stehen auf Seed 1 in `b_flat_4`, ohne Erkältung: Der Wasserhahn fällt in der Nacht auf Samstag aus und wird
erst am Montag repariert. In den übrigen Läufen ohne Heizungsausfall wird niemand krank.

Der Startwert steigt im Standard-Viertel in vier Tagen auf 100 (80 · 86 · 92 · 98 · 100).

**Gerechnet, nicht gemessen** (ungünstigste Uhrzeit):

- Der langsamste erlaubte Fall, eine Reparatur nach 72 Stunden, führt nie unter 44.
- Fällt ein Pflichtobjekt später aus, wenn der Wert bei 100 steht, kommt die Kündigung 12 bis
  13 Tage nach dem Ausfall.
- **Kündigung trotz Reparatur:** Der Wert steigt nur um 6 am Tag. Wird die Heizung ab Start erst
  nach gut 7 Tagen repariert (aus 100 nach 8), kündigt der Mieter noch bis zu 4 Tage
  danach. Bei Hahn und Herd sind es 13 und 12 Tage bis zur Reparatur. Ein Test hält den
  Heizungsfall fest: behoben an Tag 7 führt an Tag 11 zur Kündigung, an Tag 6 nicht.

## Alternativen

- **Exponentielle Glättung statt fester Tagesschritte:** Das Ziel 22,2 liegt knapp unter der Schwelle.
  Der Wert bräuchte dafür sehr lange, und niemand könnte die Tage nachrechnen.
- **Anteil der Wachzeit unter 18 °C** (Wortlaut des Issues): Der Zähler aus Notiz 0023 kennt
  die gesamte Wachzeit nicht. Siehe Frage 9.
- **Minderung im Vertrag speichern:** derselbe Zustand doppelt.
- **Früherer Termin statt „wer zuerst kündigt“:** Bei den ausgelieferten Fristen (beide 7 Tage) ist es
  dasselbe; sonst müsste eine Kündigung die andere überschreiben.
- **Wasserhahn statt Heizung im Szenario:** Die Heizung hat den höheren Satz und spricht alle drei
  Teilfaktoren an.

## Vorläufig, Fragen an Peter

Alles ist mit der Empfehlung eingebaut. Wichtig sind 1, 2, 5 und 9.

1. **Vorläufig, Frage an Peter: Wie schnell ziehen Mieter aus?** Heizung kaputt und nie repariert:
   Kündigung nach 11, Auszug nach 18 Tagen. Empfehlung: so lassen. Schneller oder langsamer
   geht es über den Tagesschritt (12 nach unten, 6 nach oben).
2. **Vorläufig, Frage an Peter: Reicht ein kaputter Wasserhahn oder Herd allein für einen
   Auszug?** Empfehlung: ja, Kündigung nach 13 Tagen. Sonst ginge nur die Heizung.
3. **Vorläufig, Frage an Peter: Zwei Mängel zugleich, höchster Satz oder Summe?** Empfehlung:
   höchster Satz, Heizung und Hahn zusammen also 40 %.
4. **Vorläufig, Frage an Peter: Zählt der Tag der Reparatur als Minderungstag?** Empfehlung:
   nein. Wer am dritten Tag repariert, verliert nichts.
5. **Vorläufig, Frage an Peter: Reparatur kurz vor oder nach der Kündigung.** Nach der Kündigung
   nimmt der Mieter sie nicht zurück. Und wer erst nach einer guten Woche repariert, dem kann
   er bis zu vier Tage **nach** der Reparatur noch kündigen. Empfehlung: beides so lassen, das ist
   der Wortlaut des Issues. Gegenvorschlag: nur kündigen, wenn am siebten Tag noch ein
   Pflichtobjekt kaputt ist.
6. **Vorläufig, Frage an Peter: Letzte Tage vor dem Auszug.** Die Minderung der angebrochenen Woche
   verfällt, die Miete wird auch nicht aufgeteilt. Empfehlung: so lassen, das spart eine
   Schlussabrechnung.
7. **Vorläufig, Frage an Peter: Startwert 80.** Das Viertel steigt in vier Tagen auf 100.
   Empfehlung: 80, damit ein neuer Mieter nicht perfekt startet.
8. **Vorläufig, Frage an Peter: Kaputtes Bett.** Es drückt nur über die Reaktionszeit, bis knapp
   78, und führt nie zum Auszug. Empfehlung: so lassen (#61, Frage 16).
9. **Vorläufig, Frage an Peter: Kälte zählt in Minuten je Kopf** statt als „Anteil der
   Wachzeit“, wie es im Issue steht. Bis eine Stunde am Tag ohne Abzug, ab zwei Stunden voll.
   Empfehlung: so lassen. Der Zähler kennt keine Wachzeit, und wer kaum zu Hause ist, leidet
   auch weniger.
10. **Vorläufig, Frage an Peter: „7 Spieltage unter 25“, zählt der erste Tag mit?** Dann kommt die
    Kündigung sechs Tage nach dem ersten Tag unter 25, sonst einen Tag später. Empfehlung: ja,
    wie beim Meldetag.
11. **Erledigt:** Der Wechsel des Szenarios auf den Wasserhahn war nur für den Fall gedacht, dass
    die 21 Tage kalte Wohnung mit Erkältungen rot wird. Sie ist auf den Seeds 1–12 grün, es bleibt bei der
    Heizung.

## Mit Erkältungen nachgemessen

Gebaut wurde ohne Erkältungen, die Zahlen oben stammen vom Stand nach dem Einmischen von #57. Geprüft:

| Frage | Ergebnis |
| --- | --- |
| Kippt der Verlauf in `vernachlaessigter_mangel`? | Nein, auf den Seeds 1–12 derselbe Wert, dieselben Tage |
| Verstöße gegen `CriticalNeeds` und `ShiftAttendance` | keine auf den Seeds 1–12 beider Szenarien |
| Rückstand in `c_flat_1` trotz Lohnausfall | 0 € |
| Reparatur in `behobener_mangel` | unverändert 32–33 Stunden, Minderung 0 |
| Läufe ohne Minderung, dazu `heizungsausfall` | weiter keine Minderung, Kündigung oder Auszug |
| Feste Beträge in `zahlungsunfaehig.rs` | gelten weiter |
| Standard-Viertel 28 Tage bei mindestens 80 | hält (Release-Test, Seeds 1–3), im Bericht auch auf 4 und 5 |
| Tests mit verkürzten Fristen, Ereignissprung mit Kälte, `rent_long_run` | grün |
| Release-Test `heizungsausfall` | **rot**: Der kranke Handwerker mit kaputter eigener Heizung zog aus. Behoben, siehe „Folgen“ |

Die Zahlen sind vor dieser Behebung gemessen und gelten unverändert: 45 der Läufe, darunter beide Szenarien
auf den Seeds 1–12, geben danach Byte für Byte denselben Bericht aus, auch dieselben Hashes. Die Seeds 13–24 und
die anderen Mängel sind danach gemessen.

`repaired_flaw_keeps_the_tenant` verlangt nur für die Heizung aus dem Szenario, dass sie am Ende heil
ist. Spätere Verschleißmängel der Wohnung dürfen am Laufende offen sein, höchstens 72 Stunden:
Das prüft `RepairTime`.

## Folgen

- **Fällt der Handwerker aus, kündigen nach 12 bis 13 Tagen alle Haushalte mit einem Mangel** an einem
  Pflichtobjekt. `mini` hat nur einen. So kam es, wenn samstags seine eigene Heizung ausfiel: Er
  wurde in der Kälte immer neu krank, sein Haushalt kündigte in 9 von 40 Läufen und zog aus. Auf Seed 1
  war das vor der Reparatur: Kündigung Tag 18, Auszug Tag 25. Danach reparierte niemand mehr, und
  bis Tag 166 waren alle 13 Haushalte weg. Deshalb arbeitet er mit einem Auftrag in der
  eigenen Wohnung jetzt auch krank (Notiz 0045, Frage 3): repariert am Montag, keine
  Kündigung in 40 Läufen. Kommt der Auftrag erst nach gut einer Woche oder nie, zieht er weiter aus.
  Der Jahreslauf prüft, dass niemand auszieht (Notiz 0048, dort auch die Folgen für
  die übrigen Haushalte); an der Formel ist dafür nichts zu ändern.
- **Hahn und Herd landen nur 2,8 Punkte unter der Schwelle.** Jeder neue Teilfaktor (Sauberkeit, Miete,
  Lärm in M5) hebt das Ziel an, dann ist neu zu kalibrieren. Der Validator warnt, wenn ein
  einzelner Mangel nicht mehr genügt, zählt aber nur die Temperatur als Rest. Ein neuer
  Faktor muss dort mit in die Rechnung, sonst schweigt die Warnung gerade dann.
- **Vertrag des Spielers (4.x):** Bekommt er einen über `open_contract`, würde er bewertet, und nach
  sieben Tagen unter 25 würde für ihn gekündigt; `move_out` entfernte ihn wie jeden. Empfehlung:
  bewerten und mindern ja, selbsttätig kündigen nein. *Nachtrag:* Er hat einen Vertrag, wird aber
  gar nicht bewertet (Nachtrag in Notiz 0050); gemindert wird wie bei allen nach einer Meldung.
- **Jahreszeit:** Der Satz von 40 % gilt laut #61 für die Heizperiode. Der Code prüft keine Jahreszeit, weil
  das MVP fest im Spätherbst spielt. Echte Jahreszeiten brauchen einen zweiten Satz.
- **Neuvermietung (M5):** Ein neuer Mieter erbte die offenen Mängel und ihre Reaktionszeit. Dann ist auf
  den Vertragsbeginn zuzuschneiden. *Nachtrag:* für die Reaktionszeit umgesetzt, siehe Notiz 0098.
- **Schlafverhalten (#159):** Ändert es die Wachzeit, sind die Grenzen in Minuten je Kopf nachzumessen.
- **Monitor (#60, zweiter Teil)** liest `satisfaction()` und `satisfaction_details()`. Nach einem Auszug
  und direkt nach dem Laden fehlt dort ein Eintrag.
- **Speicherstände von vor #56** laden weiter: Fehlende Werte legt der nächste Morgen mit 80 an.
- **Neues Pflichtobjekt:** Neben `balance.ron` muss die Prüfung der Erwartung mit
  (`ReductionRates::of` in `city_headless`).
