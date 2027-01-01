# 0045 – Status-Effekte: Erkältung und Erschöpfung

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 2b (M2, Aufgabe 2.11, Issue #57)
- **Ergänzt:** 0023 (Erkältungszähler, offener Punkt zum Weckreiz), 0026 (Betrieb
  ohne kranke Mitarbeiter), 0028 (Kette Heizungsausfall)

> **Ergänzt durch Notiz 0076 (2026-12-31):** Die Arbeitsqualität wirkt, wenn der Spieler selbst kassiert.
>
> **Ergänzt durch Notiz 0094 (2027-01-01):** Sind alle krank, öffnet der Betrieb mit einer Aushilfe.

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

**Festgelegt (Peter, 2026-12-24):** Der Energieverbrauch bei Erkältung ist niedriger als
im Projektplan (×1,25 statt ×1,5), und wer krank arbeitet, wird langsamer gesund.

## Entscheidung

### Content

- `content/status_effects.ron` enthält beide Effekte. Auslöser- und Endarten sind
  Enums in `city_content::status`, die Werte stehen im Content:

| | Erkältung (`cold`) | Erschöpfung (`exhaustion`) |
| --- | --- | --- |
| Auslöser | 8 h in Innenräumen unter 16 °C | Energie 4 h am Stück unter 15 |
| Intensität | Start 0,4; je Stunde Kälte +0,05, Wärme −0,01, schlafend −0,015; mindestens 0,1 | immer 1 |
| Ende | nach 48–96 h, gezogen beim Ausbruch; bei der Arbeit läuft die Zeit halb so schnell | nach 6 h Schlaf, zusammengezählt |
| Wirkung | Energie sinkt 1,25-mal so schnell | Bedürfnisanteil von Schlaf zählt doppelt |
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

- `status_tick` läuft alle 5 Spielminuten in `SimSet::Periodic`, direkt nach dem
  Raumklima. Der Ereignissprung braucht deshalb keinen neuen Termin.
- Auslöser und Erholungsschlaf zählen einen 5-Minuten-Abschnitt nur, wenn die Bedingung
  an beiden Enden gilt. So kommt keine Erkältung vor vollen 8 Stunden.
- Der Kältezähler sinkt ab 18 °C halb so schnell, wie er steigt. Zwischen 16 und
  18 °C, draußen und in der Außenwelt bleibt er stehen.
- Die Restdauer läuft überall ab, auch unter 16 °C. Ab 18 °C sind es 125 %, schlafend
  25 Punkte mehr. Wer in der Kälte gesund wird, kann nach 8 Stunden wieder krank werden.
- **Krank arbeiten:** Wer in der eigenen Schicht am Arbeitsplatz ist, heilt mit
  `working_percent` (50 %), auch im Warmen, und die Intensität sinkt halb so schnell. Am
  Arbeitsplatz heißt: in einem Raum des Betriebs, als Pendler auswärts, als Handwerker
  auch beim Kunden. Der Weg, die Pause zu Hause und Tage mit Krankmeldung heilen
  normal. Das folgt aus Tagesplan und Ort und braucht keinen neuen Zustand. Für die
  Erschöpfung gilt es nicht. Erlaubt sind 1–100 %; mit 0 würde nie gesund, wer immer arbeitet.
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
- **Ausnahme: Auftrag in der eigenen Wohnung.** Solange ein Handwerker dort einen offenen
  Auftrag hat (vergeben, noch nicht fertig), meldet er sich nicht krank und geht zur
  Schicht. Dabei heilt er langsamer. Eine laufende Krankmeldung setzt nur für diese
  Schicht aus; nach der Reparatur gilt wieder die normale Regel. Ist drei Stunden vor der
  Schicht noch kein Auftrag vergeben, meldet er sich krank und geht frühestens zur nächsten.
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

Alle Punkte sind so gebaut, wie es hier steht. Nummer 1 ist entschieden.

1. **Festgelegt (Peter, 2026-12-24):** Energie-Abbau ×1,25 statt ×1,5, dazu heilt langsamer,
   wer krank arbeitet. Wie viel langsamer, ist Frage 10.
2. **Vorläufig, Frage an Peter: Gilt die Krankmeldung bis zur Genesung?** Ja. Im
   Prototyp gingen Kranke unter 0,7 wieder arbeiten und fielen auf Energie 0 bis 10.
   Der Preis: Auch bei schwacher Resterkältung fällt die Schicht aus, selbst wenn die
   Person kurz nach der Meldezeit gesund wird.
3. **Vorläufig, Frage an Peter: Heilt eine Erkältung in der Kälte, und wer repariert, wenn der
   Handwerker selbst friert?** Sie heilt mit normaler Geschwindigkeit. Zuerst stand die
   Restdauer unter 16 °C still, dann blieb der einzige Handwerker für immer krank. Auch
   danach erkrankte er in der Kälte immer neu und meldete sich weiter krank. Mit der
   Zufriedenheit (Notiz 0047) wurde das zur Falle: Sein Haushalt kündigte und zog weg,
   danach reparierte im Viertel niemand mehr. Jetzt geht er mit einem offenen Auftrag in der
   eigenen Wohnung trotz Krankheit zur Schicht (Zahlen unter „Folgen“). Das gilt für jeden Auftrag dort,
   auch für Hahn, Herd und das Bett, obwohl ein kaputtes Bett nie zum Auszug führt. Eine Fremdfirma,
   die einspringt, wäre eine neue Regel und ist nicht gebaut. Offen ist auch, ob der eigene
   Auftrag Vorrang bekommen soll: Bei langer Schlange arbeitet er sich sonst krank herunter
   (siehe „Grenzen“). Empfehlung: vorerst nicht. In den Läufen ohne
   künstliche Schlange stand nie ein Auftrag vor seinem.
4. **Vorläufig, Frage an Peter: Bekommt der Handwerker Lohn bei Krankheit?** Ja, er ist
   angestellt. #61 nennt nur Bäcker und Verkäufer.
5. **Vorläufig, Frage an Peter: Wann meldet man sich krank?** 3 Stunden vor der Schicht.
   Eine laufende Schicht wird zu Ende gearbeitet.
6. **Vorläufig, Frage an Peter: Gilt der Schlafzuschlag auch in der Schicht?** Ja. Ein
   Erschöpfter kann also von der Arbeit nach Hause gehen. Seit dem
   Energie-Abbau ×1,25 war in keinem gemessenen Lauf mehr jemand erschöpft; mit ×1,5 fiel
   die „Schichtzeit“ in einzelnen Läufen unter die verlangten 90 %.
7. **Vorläufig, Frage an Peter: Gleicht die Sozialleistung den Lohnausfall aus?** Ja, der gekürzte
   Lohn zählt als Einkommen. Fällt der Haushalt unter die Schwelle, wird aufgestockt. Beim
   Wohnkostenanteil (Notiz 0031) ist es ebenso: Er deckt die Miete, wenn zwei Pendler eine
   ganze Woche fehlen. Ohne ihn bliebe sie als Rückstand stehen.
8. **Vorläufig, Frage an Peter: Wie stark verkürzen Wärme und Schlaf?** Wärme um 25 %,
   Schlaf um weitere 25 Punkte. Eine Erkältung kann damit kürzer als 2 Tage sein;
   48–96 h ist die gezogene Dauer.
9. **Vorläufig, Frage an Peter: Was darf ein Kranker in der ausgefallenen Schicht?** Schlafen,
   ausruhen, fernsehen, kochen und zu Hause essen. Kiosk und Bäckerei kosten einen
   Abzug, eine Haushaltsaufgabe bekommt er für diese Zeit nicht. Gemessen ist er dann
   zu 96 % zu Hause.
10. **Vorläufig, Frage an Peter: Wie viel langsamer heilt, wer krank arbeitet?** Halb so
    schnell wie in Ruhe (50 %). Dass es langsamer geht, ist festgelegt.
11. **Vorläufig, Frage an Peter: Zählt beim Handwerker der Einsatz beim Kunden als
    Arbeitsplatz?** Ja, wie die Werkstatt. Der Weg dorthin zählt nicht.
12. **Vorläufig, Frage an Peter: Passen die übrigen Zahlen der Erkältung?** Der Zähler
    sinkt halb so schnell, wie er steigt. Nach dem Ausbruch dauert es gut 6 weitere Stunden
    Kälte bis zur Schwelle der Krankmeldung (0,7).

## Alternativen

- **Krankmeldung täglich neu ab 0,7:** weniger Fehltage, aber Kranke arbeiten mit
  schnellerem Energieverlust weiter (Frage 2).
- **Auftrag in der eigenen Wohnung vorziehen:** Mit 3 Aufträgen davor (Seeds 1–20) wäre sie samstags und
  sonntags immer am Montag repariert statt spätestens am Dienstag. Für die Falle reicht die
  Reihenfolge der Vergabe, deshalb nicht gebaut.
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

**Gemessen** mit eingemischtem main (95e3f9c), wo nichts anderes dabeisteht.

- **Standard-Viertel:** In `mini_7_tage` wird auf den Seeds 1–36 niemand krank oder
  erschöpft. In `maengel_14_tage` kann eine Heizung ausfallen: Auf 8 von 36 Seeds
  erkranken dann zwei Bewohner, ohne Verstoß.
  Auf Seed 1 gleicht der Report dort, in `mini_14_tage`, `heizung_reparatur`, `lod0_3_tage`
  und `zahlungsunfaehiger_mieter` dem von main, bis auf die Hashes und die neuen
  Kennzahlen.
- **Heizungsausfall:** In `heizungsausfall` und `maengel_7_tage` (je 36 Seeds) erkranken
  genau die drei Bewohner der kalten Wohnung. Die Erkältungen dauern im Mittel
  54 Stunden, höchstens 70. Die beiden Pendler fehlen zusammen 4 bis 6 Tage. Keine Erwartung ist
  verletzt, niemand ist erschöpft.
- **Gate:** Der Release-Test `heizungsausfall` prüft die Kette auf den Seeds 1–3 mit
  Zeitstempeln und gegen einen Lauf ohne Ausfall, dazu je einen Ausfall am Samstag beim
  Handwerker (am Montag repariert, niemand kündigt) und am Dienstag bei zwei Pendlern.
  Kein Szenario kommt in die Ausnahme für die eigene Wohnung (15 Szenarien, Seeds 1–3). Deshalb stellt
  `sick_craftsman` im Release-Test `speicherstand` sie nach und vergleicht vollen Lauf, Ereignissprung
  und geladene Stände.
- **Ausfall unter der Woche:** Die Kranken bleiben meist unter 0,7 und arbeiten weiter.
  Je 40 Seeds über 14 Tage (Handwerker 32 Tage). „Vorher“ ist der Stand 57f378b mit main
  3fe0f66, ×1,5 und ohne die Regel zum Arbeiten:

  | Ausfall | „kritische Bedürfnisse“ verletzt, vorher → jetzt | Dauer Mittel/höchstens, vorher → jetzt |
  | --- | --- | --- |
  | Dienstag 06:00, `b_flat_3` | 37 → 0 | 57/75 h → 65/84 h |
  | Dienstag 14:00, `b_flat_6` | 40 → 0 | 55/75 h → 68/91 h |
  | Sonntag 13:00, `a_flat_5` (Handwerker) | 40 → 0 | 55/74 h → 63/88 h |
  | Samstag 13:00, `a_flat_5` (Handwerker) | 22 → 0 | 58/83 h → 61/87 h |

  Mit main 3fe0f66 und beiden neuen Regeln war es 1 von 160 Läufen. Erschöpft war mit den
  neuen Regeln niemand. Die beiden Zeilen zum Handwerker stammen aus der Zeit vor der Ausnahme
  für die eigene Wohnung.

- **Heizungsausfall beim Handwerker** (`a_flat_5`), je 40 Seeds über 28 Tage, mit main 6a89701 und der
  Zufriedenheit, ohne → mit der Ausnahme für die eigene Wohnung:

  | | Freitag 18:00 | Samstag 13:00 | Sonntag 04:00 | Sonntag 13:00 |
  | --- | --- | --- | --- | --- |
  | repariert | 40 → 40 | 38 → 40 | 40 → 40 | 40 → 40 |
  | Tag der Reparatur, Median | 6 → 6 | 12,5 → 8 | 11 → 8 | 8 → 8 |
  | spätestens | 6 → 6 | 23 → 8 | 16 → 8 | 8 → 8 |
  | Kündigungen und Auszüge im Viertel | 0 → 0 | 9 → 0 | 1 → 0 | 0 → 0 |
  | „kritische Bedürfnisse“ verletzt, Erschöpfte | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 |
  | Erkältungen je Lauf | 1,9 → 1,9 | 10,2 → 4,0 | 7,5 → 4,0 | 3,5 → 3,5 |
  | Dauer Mittel/höchstens | 56/77 h → 56/77 h | 61/87 h → 56/78 h | 61/85 h → 56/75 h | 63/88 h → 63/88 h |

  Tag 8 ist der Montag, der erste Arbeitstag. Ob die Ausnahme greift, hängt an der Uhrzeit: Bei Ausfall am
  Freitag um 18:00 und am Sonntag um 13:00 ist er zur Meldezeit nicht krank genug, bei Ausfall am Sonntag
  um 04:00 schon. Das ist der wichtigere Fall, denn durch Tagesverschleiß fallen Heizungen
  zwischen 04:00 und 05:15 aus (Notiz 0028).
- **Knapper Abstand** (mit main b691a85 gemessen): In `heizung_reparatur` erreicht der Zähler bis zu 6,7 von
  8 Stunden. Eine etwas spätere Reparatur brächte dort Erkältungen (wichtig für #58).
- **Laufzeit** (mit main 413a01f gemessen, vor der Regel zum Arbeiten): `last_300` braucht rund 7 % länger als
  main, knapp die Hälfte davon entfällt auf `status_tick`.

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
- **Kranker Handwerker.** Im Viertel gibt es nur einen. Meldet er sich krank, bleiben die Aufträge
  der anderen liegen, bis er wieder arbeitet.
- **Eigener Auftrag hinter anderen.** Aufträge gehen weiter der Reihe nach. Stehen Mängel aus
  Haus A davor, geht der Handwerker so lange täglich krank arbeiten. Je 40 Seeds, Ausfall am
  Samstag und am Sonntag: mit 3 Aufträgen davor ist seine Wohnung spätestens an Tag 9 warm, mit
  6 an Tag 10, mit 12 an Tag 12. In keinem Lauf kündigt jemand.
  **Der Preis bei langer Schlange:** Er arbeitet krank ganze Schichten durch. Je 80 Läufe, ohne → mit der
  Ausnahme:

  | Aufträge davor | „kritische Bedürfnisse“ verletzt (fast immer Energie) | jemand erschöpft | Mieter kündigen |
  | --- | --- | --- | --- |
  | 6 | 31 → 61 | 1 → 34 | 51 → 0 |
  | 12 | 40 → 69 | 0 → 47 | 80 → 0 |

  Mit 3 Aufträgen davor macht die Ausnahme bei den Bedürfnissen keinen Unterschied (Seeds 1–20: je 3 von 40
  Läufen verletzt, niemand erschöpft).
- **Die Ausnahme hilft nur, wenn ein Auftrag vergeben ist.** Hat der Eigentümer bis Tag 9 kein Geld (je 8 Seeds,
  Ausfall am Samstag), kommt der Auftrag erst an Tag 16, repariert wird am selben Tag, und der Haushalt
  kündigt trotzdem (Notiz 0047, Frage 5). Bei der Politik „nie“ ist es ebenso, und auch, wenn die Reparatur bis
  Tag 15 jeden Tag scheitert. Danach repariert im Viertel niemand mehr. Dasselbe droht, wenn der einzige
  Handwerker aus einem anderen Grund wegzieht, etwa durch Räumung. Alle diese Lagen waren künstlich, in 56 Tagen
  kam keine von selbst vor (je 12 Seeds, vier Startlagen). Die Folgen für das Viertel sind in
  Notiz 0048 gemessen.
- **Arbeiten mit leichter Erkältung.** Wer nie 0,7 erreicht, arbeitet weiter und ist länger
  krank. Dauerhaft krank bleibt dadurch niemand: Auch mit 96 gezogenen Stunden, täglich
  10 Stunden Schicht und ohne Wärme wären es gut 5 Tage. Gemessen sind höchstens
  93 Stunden, in einem Lauf mit 12 Aufträgen vor dem des Handwerkers.
- **Testviertel ohne Heizung.** In `test_support::DISTRICT` gibt es keinen Heizkörper;
  Tests über mehrere Tage nehmen die Erkältung mit `without_cold` heraus.
