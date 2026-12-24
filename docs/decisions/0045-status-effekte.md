# 0045 – Status-Effekte: Erkältung und Erschöpfung

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 2b (M2, Aufgabe 2.11, Issue #57)
- **Ergänzt:** 0023 (Erkältungszähler, offener Punkt zum Weckreiz), 0026 (Betrieb
  ohne kranke Mitarbeiter), 0028 (Kette Heizungsausfall)

## Kontext

Das Gate von M2 verlangt „Heizungsausfall bis zur Reparatur kausal korrekt,
inklusive Erkältung“. Auskühlung, Meldung und Reparatur gab es schon (Notizen 0023
und 0028). Es fehlten die Folgen für die Bewohner: Erkältung, Krankmeldung,
weniger Lohn. Dazu kommt die Erschöpfung aus dem Projektplan.

Festgelegt in #61:

- **19:** Ein Zähler steigt unter 16 °C, sinkt in Wärme langsam und löst bei 8 Stunden
  aus. Die Intensität beginnt bei 0,4 und steigt, solange es kalt bleibt. Dauer 2–4
  Tage aus dem `AgentRng`.
- **20:** Bäcker und Verkäufer bekommen bei Krankheit weiter Lohn, Pendler nicht.
- **28:** Erschöpfte bewegen sich in M2 nicht langsamer.
- **29:** Die Arbeitsqualität wird nur gespeichert.

## Entscheidung

### Content

- `content/status_effects.ron` enthält beide Effekte. Auslöser- und Endarten sind
  Enums in `city_content::status`, die Werte stehen im Content:

| | Erkältung (`cold`) | Erschöpfung (`exhaustion`) |
| --- | --- | --- |
| Auslöser | 8 h in Innenräumen unter 16 °C | Energie 4 h am Stück unter 15 |
| Intensität | Start 0,4; je Stunde Kälte +0,05, Wärme −0,01, schlafend −0,015; mindestens 0,1 | immer 1 |
| Ende | nach 48–96 h, gezogen beim Ausbruch | nach 6 h Schlaf, zusammengezählt |
| Wirkung | Energie sinkt 1,5-mal so schnell | Bedürfnisanteil von Schlaf zählt doppelt |
| Krankmeldung | ab 0,7 | – |
| Arbeitsqualität | −30 %, ohne Wirkung | −40 %, ohne Wirkung |

- `sick_pay` in `roles.ron`: `Unpaid` nur beim Pendler, sonst gilt Fortzahlung.
- Neu im Interaktionsvertrag sind die Bedingung `HasStatus` und der Effekt
  `SetStatus`. Beide gelten nur für den ersten Akteur; ein Abbruch setzt nichts.
  Kein Content nutzt sie bisher.
- Schema und Verweise prüft die Registry beim Laden. Damit meldet sie auch
  `--validate` (Regel 7).
- **Ladeprüfung zu `wake_below`:** Ein Effekt darf keine Abbaurate ändern, deren
  Bedürfnis in einem `wake_below` steht. Endet er mitten im Schlaf, müsste sonst der
  Weckreiz nach hinten rücken; das kann die Simulation nicht (offen aus Notiz 0023).
  Energie steht in keinem `wake_below`. Wer später Hunger, Durst, Blase oder Hygiene
  ändern will, muss zuerst das Ende ohne Weckreiz in `ActiveInteraction` speichern.

### Verlauf

- `status_tick` läuft alle 5 Spielminuten als letztes System in `SimSet::Periodic`,
  nach dem Raumklima. Der Ereignissprung braucht deshalb keinen neuen Termin.
- Auslöser und Erholungsschlaf zählen einen 5-Minuten-Abschnitt nur, wenn die Bedingung
  an beiden Enden gilt. So kommt keine Erkältung vor vollen 8 Stunden.
- Der Kältezähler sinkt ab 18 °C halb so schnell, wie er steigt. Zwischen 16 und
  18 °C, draußen und in der Außenwelt bleibt er stehen.
- Die Restdauer läuft überall ab, auch unter 16 °C. Ab 18 °C sind es 125 %, schlafend
  25 Punkte mehr. Wer in der Kälte gesund wird, kann nach 8 Stunden wieder krank werden.
- `set_status` und `end_status` sind die einzigen Wege in einen Effekt und hinaus.
  Beide passen die Abbaurate sofort an (`ModifierSource::StatusEffects`), damit bleibt
  `needs_at` exakt. Der Effekt weckt niemanden und bricht nichts ab.
- Der Schlafzuschlag ist ein eigener Teilscore, `CandidateScore::status_bonus`. Er
  steht im `DecisionLog` und im Monitor („Status +“).

### Krankmeldung

- Über jede Schicht wird einmal entschieden, 3 Stunden vor ihrem Beginn. Ist die
  Intensität dann mindestens 0,7 oder läuft schon eine Krankmeldung, fällt die Schicht
  aus.
- Im Tagesplan wird aus dem Arbeitsblock der weiche Block „Krank“
  (`BlockKind::Sick`) mit gleichen Zeiten.
- Der Betrieb plant ohne die Kranken. Bleibt niemand übrig, ist „heute
  geschlossen“.
- Beim Handwerker wartet der Auftrag, bis er wieder arbeitet.
- Der Wochenlohn sinkt um den Anteil der ausgefallenen Schichten der Vorwoche. Zwei
  von fünf Tagen kosten einen Pendler 256 € von 640 €. Gebucht wird nur der gekürzte
  Betrag, die Geld-Erhaltung gilt ohne Sonderfall.

### Erwartungen und Kennzahlen

- „Schichtzeit“ überspringt Tage mit Krankmeldung. „Öffnungszeit“ entfällt nur, wenn alle
  krankgemeldet sind, die in dem Laden an dem Tag Schicht hätten. Die Grenzen für kritische
  Bedürfnisse gelten auch für Kranke.
- Neue Kennzahlen je Tag, im JSON unter `status`, im CSV am Ende jedes Tages:

| CSV-Zeile | Schlüssel | Bedeutung |
| --- | --- | --- |
| `status_faelle` | Effekt | an dem Tag begonnen |
| `status_aktiv` | Effekt | Betroffene am Tagesende |
| `status_dauer_mittel_h`, `status_dauer_max_h` | Effekt | Dauer der seit dem Start beendeten Fälle |
| `krankmeldungstage` | Rolle | an dem Tag ausgefallene Schichten |
| `lohnausfall_cent` | – | am Zahltag nicht gezahlter Lohn |

- `lohnausfall_cent` steht immer da, die anderen Zeilen nur, wenn es etwas zu zählen gibt.
- Die Betroffenen am Tagesende kommen aus dem Zustand, alles andere aus den
  Ereignissen. Wer krank wegzieht, zählt danach nicht mehr als betroffen, und sein
  Fall geht nicht in die Dauer ein.

### Zustand

| Typ | Art |
| --- | --- |
| `StatusEffects` (Komponente: laufende Effekte, Zähler) | gespeichert, im Hash |
| `SickLeave` (Komponente: krankgemeldete Tage) | gespeichert, im Hash |
| `StatusCatalog` (Ressource) | aus dem Content, nicht gespeichert |
| `StatusEvents` (Ressource) | flüchtig, nicht im Hash und nicht gespeichert |

Beim Laden (Notiz 0051):

- `StatusEvents` schreibt die Simulation nur; Lohnausfall und Dienstplan lesen
  `SickLeave`. Nach dem Laden beginnt die Zeitleiste leer.
- Nennt der Stand einen Effekt, den der Content nicht mehr kennt, scheitert das Laden
  mit seinem Namen, auch wenn erst der Auslöser zählt.
- Geänderte Faktoren in `need_decay` gelten ab dem Laden auch für laufende Effekte. Eine
  schon gezogene Restdauer bleibt.

### Spieler

Der Spieler (Notiz 0050) erkältet sich und erschöpft wie alle, seine Energie sinkt dann
schneller. Ohne Stelle gibt es weder Krankmeldung noch Lohnausfall, und in den
Kennzahlen des Reports zählt er nicht mit. Eine Anzeige dafür hat die Ansicht noch nicht.

## Vorläufig, Frage an Peter

Alle neun Punkte sind so gebaut, wie es hier steht.

1. **Vorläufig, Frage an Peter: Passen die Zahlen der Erkältung?** Der Zähler sinkt halb so
   schnell, wie er steigt. Nach dem Ausbruch dauert es gut 6 weitere Stunden Kälte bis
   zur Schwelle der Krankmeldung (0,7). Offen ist vor allem der Energie-Abbau ×1,5 aus
   dem Projektplan: Fällt die Heizung unter der Woche aus, bleibt die Erkältung oft unter
   0,7. Der Kranke arbeitet weiter und seine Energie fällt unter 10 (Zahlen unter
   „Folgen“). Gebaut ist ×1,5; empfohlen wird ×1,25.
2. **Vorläufig, Frage an Peter: Gilt die Krankmeldung bis zur Genesung?** Ja. Im
   Prototyp gingen Kranke unter 0,7 wieder arbeiten und fielen auf Energie 0 bis 10.
   Der Preis: Auch bei schwacher Resterkältung fällt die Schicht aus, selbst wenn die
   Person kurz nach der Meldezeit gesund wird.
3. **Vorläufig, Frage an Peter: Heilt eine Erkältung in der Kälte?** Ja, mit normaler
   Geschwindigkeit. Zuerst stand die Restdauer unter 16 °C still. Dann blieb der einzige
   Handwerker krank, wenn am Wochenende seine eigene Heizung ausfiel, und niemand
   reparierte mehr etwas. Jetzt dauerte es noch 3 bis 10 Tage (gemessen vor dem
   Einmischen von main). Mit main sind es im Release-Test auf den Seeds 1–3 5, 18 und
   6 Tage, auf Seed 2 mit 25 Erkältungen in der Wohnung. Eine Fremdfirma, die einspringt,
   wäre eine neue Regel und ist nicht gebaut.
4. **Vorläufig, Frage an Peter: Bekommt der Handwerker Lohn bei Krankheit?** Ja, er ist
   angestellt. #61 nennt nur Bäcker und Verkäufer.
5. **Vorläufig, Frage an Peter: Wann meldet man sich krank?** 3 Stunden vor der Schicht.
   Eine laufende Schicht wird zu Ende gearbeitet.
6. **Vorläufig, Frage an Peter: Gilt der Schlafzuschlag auch in der Schicht?** Ja. Ein
   Erschöpfter kann also von der Arbeit nach Hause gehen. In den Szenarien ist niemand
   erschöpft. Bei Ausfällen unter der Woche kommt es vor: Die „Schichtzeit“ fiel dann in
   einzelnen Läufen auf 79 bis 89 % (verlangt sind 90 %).
7. **Vorläufig, Frage an Peter: Gleicht die Sozialleistung den Lohnausfall aus?** Ja, der gekürzte
   Lohn zählt als Einkommen. Fällt der Haushalt unter die Schwelle, wird aufgestockt.
8. **Vorläufig, Frage an Peter: Wie stark verkürzen Wärme und Schlaf?** Wärme um 25 %,
   Schlaf um weitere 25 Punkte. Eine Erkältung kann damit kürzer als 2 Tage sein;
   48–96 h ist die gezogene Dauer.
9. **Vorläufig, Frage an Peter: Was darf ein Kranker in der ausgefallenen Schicht?** Schlafen,
   ausruhen, fernsehen, kochen und zu Hause essen. Kiosk und Bäckerei kosten einen
   Abzug, eine Haushaltsaufgabe bekommt er für diese Zeit nicht. Gemessen ist er dann
   zu 96 % zu Hause.

## Alternativen

- **Krankmeldung täglich neu ab 0,7:** weniger Fehltage, aber Kranke arbeiten mit
  schnellerem Energieverlust weiter (Frage 2).
- **Ausnahme für Kranke bei den kritischen Bedürfnissen:** würde die Erwartung
  abschwächen. Nötig war sie nicht.
- **`ClimateExposure` als Zähler nutzen:** Sie steigt nur und ist die Grundlage für #56. Die
  Erkältung hat einen eigenen Zähler, der auch sinkt.
- **Effekte als Rust-Enum statt Content-ID:** Jeder weitere Effekt bräuchte dann Code,
  auch mit bekannten Auslösern.
- **Restdauer in der Kälte anhalten oder halbieren:** Gemessen mit Ausfall beim
  Handwerker am Samstag und am Sonntag, je 8 Seeds über 28 Tage, vor dem Einmischen von
  main. Angehalten wird in 0 von
  16 Läufen repariert, halb so schnell in 14 von 16, mit normaler Geschwindigkeit in
  allen 16.
- **Weckreiz in beide Richtungen rechnen:** bräuchte ein weiteres Feld im Zustand und hätte
  heute keinen Nutzer. Stattdessen gibt es die Ladeprüfung.

## Folgen

**Gemessen** mit eingemischtem main (413a01f), wo nichts anderes dabeisteht.

- **Standard-Viertel:** In `mini_7_tage` wird auf den Seeds 1–36 niemand krank oder
  erschöpft. In `maengel_14_tage` kann eine Heizung ausfallen: Auf 8 von 36 Seeds
  erkranken dann zwei Bewohner, ohne Verstoß. Auf Seed 1 bleibt in beiden Szenarien alles wie
  auf main, bis auf die Hashes und die neuen Kennzahlen; Tagesabläufe und Snapshots auch.
- **Heizungsausfall:** In `heizungsausfall` und `maengel_7_tage` (je 36 Seeds) erkranken
  genau die drei Bewohner der kalten Wohnung. Die Erkältungen dauern im Mittel
  53 Stunden, höchstens 70. Die beiden Pendler fehlen zusammen 4 bis 6 Tage. Keine Erwartung ist
  verletzt, niemand ist erschöpft.
- **Gate:** Der Release-Test `heizungsausfall` prüft die Kette auf den Seeds 1–3 mit
  Zeitstempeln und gegen einen Lauf ohne Ausfall, dazu je einen Ausfall am Samstag beim
  Handwerker und am Dienstag bei zwei Pendlern.
- **Ausfall unter der Woche** (vor dem Einmischen gemessen, Basis b691a85): Fällt die
  Heizung in `b_flat_3` dienstags um 06:00 aus, ist in 8 von 8 Seeds die Erwartung „kritische Bedürfnisse“ verletzt und jemand erschöpft,
  ohne Erkältung in keinem. Mit ×1,25 oder ×1,1 statt ×1,5 sind es ebenfalls 0 von 8.
  Kein Szenario in der CI zeigt das heute; für #58 muss es entschieden sein.
- **Knapper Abstand** (ebenfalls vorher gemessen): In `heizung_reparatur` erreicht der Zähler bis zu 6,7 von
  8 Stunden. Eine etwas spätere Reparatur brächte dort Erkältungen (wichtig für #58).
- **Laufzeit:** `last_300` braucht rund 7 % länger als main, knapp die Hälfte davon
  entfällt auf `status_tick`.

**Grenzen:**

- **Arbeitsqualität ohne Wirkung bis M4.** `work_quality` steht im Content, aber niemand
  liest es. Interaktionen von NPCs haben noch keine Qualität; das kommt mit 4.6
  und 4.7.
- **Meldung nach 04:00.** Haushaltsaufgaben werden um 04:00 verteilt. Wer sich danach
  krankmeldet (Schichten ab 07:00), kann schon eine haben und geht dann in seiner
  freien Zeit einkaufen, auch krank.
- **Ladenausfall nach 04:00.** Der Kiosk öffnet um 08:00, sein Personal meldet
  sich also gegen 05:00 krank. Schon verteilte Einkäufe werden nicht neu geplant; sie laufen wie
  bei weggezogenem Personal.
- **Lange kalte Wohnung.** Solange niemand repariert, erkranken die Bewohner immer wieder,
  und Pendler verlieren Lohn. Das zählt für Zufriedenheit und Balancing (#56, #58).
- **Heizungsausfall beim Handwerker.** Im Viertel gibt es nur einen. Ist er krank, bleiben
  alle Aufträge liegen, und die „Reparaturzeit“ von 72 Stunden ist verletzt.
- **Arbeiten mit leichter Erkältung.** Wer nie 0,7 erreicht, arbeitet mit schnellerem
  Energieverlust und fällt dabei oft unter die kritische Grenze (Frage 1).
- **Testviertel ohne Heizung.** In `test_support::DISTRICT` gibt es keinen Heizkörper;
  Tests über mehrere Tage nehmen die Erkältung mit `without_cold` heraus.
