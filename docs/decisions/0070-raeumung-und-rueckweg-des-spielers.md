# 0070 – Räumung und Rückweg des Spielers

- **Status:** vorgeschlagen, zwei Punkte festgelegt, vierzehn vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Aufgabe 4.9, Issue #171)
- **Ergänzt:** 0017 (Notunterkunft), 0027 (Tafel), 0031 (Mietverträge), 0050 (Der Spieler als
  Agent), 0057 (Postfach), 0058 (Autopilot), 0062 (Tagesrückblick)
- **Bezug:** 0051 (Speicherstand), 0060 (Szenario-Start), 0064 (Gelegenheitsjobs)

## Kontext

Bisher verschwand der Spieler bei der Räumung wie jeder Bewohner, und das Spiel war zu Ende. Der
Projektplan will keine Sackgassen: Aus der Notunterkunft führt immer ein Weg zurück. Für die
Fragen 2, 4, 5 und 13 in #178 gelten vorläufig die Empfehlungen dort.

## Entscheidung

### Mahnwesen

**Festgelegt (Peter, 2026-12-31):** Volle Zahlung nach der Kündigung rettet dem Spieler bis zur Räumung die
Wohnung. Für Bewohner gilt das nicht.

- Die Fristen aus Notiz 0031 bleiben: fällig an Tag 7, Mahnung 8, zweite Mahnung mit 5 % Gebühr 14,
  Kündigung 21, Räumung 28. Mahnung und zweite Mahnung nennen jetzt den nächsten Termin.
- **Von Hand zahlen:** Neuer Intent `PayArrears { amount }`. Er geht auch an die 150 €, die die
  Abbuchung stehen lässt. Im Postfach zahlt Eingabe den Rückstand, wenn eine Nachricht zur offenen
  Miete gewählt ist. Reicht das Geld nicht, zahlt sie, was da ist.
- **Schonfrist, nur für den Spieler:** Zahlt er vor der Räumung alles, ist die Kündigung vom
  Tisch und der Vertrag läuft weiter (`RentEventKind::Reinstated`). Eine Teilzahlung ändert nichts.
  Am Morgen der Räumung wird vorher noch einmal abgebucht, aber nur, wenn es für alles reicht: Geld,
  das an diesem Morgen kommt, zählt noch. Für Bewohner bleibt es bei Notiz 0031.

### Räumung

- Der Vertrag endet, die Kaution deckt den Rückstand, der Rest verfällt. Der Spieler behält
  Haushalt und Kasse; `Household::home` ist jetzt eine `Option`.
- **Wo er danach steht:** War er zu Hause, im Schlafsaal der Notunterkunft. War er unterwegs, bleibt
  er, wo er ist. Was er gerade tat, bricht ab; ein Schlafender wacht auf und bekommt seinen Rückblick.
- Eine Pose aus der alten Wohnung gilt danach nicht mehr, denn die Ansicht braucht einen Moment.
  Ein Reparaturjob öffnet ihm auch diese Tür.
- **Besitz:** Was ihm in der Wohnung gehört, liegt danach in einem Karton im Gemeindezentrum
  (`belongings_box`). Abholen kostet einmal 10 €, auch wenn er mehrmals tragen muss. Was er bei sich
  trägt, behält er, auch Unbezahltes.

### Essen ohne Wohnung

- Wer keine Wohnung hat, bekommt an der Tafel essfertige Portionen (`ready_meal`), so viele, dass sie
  bis zur nächsten Ausgabe reichen (Mengenregel aus Notiz 0027, abzüglich dessen, was er trägt). Es gibt
  keine Einkommensgrenze, damit er für die Kaution sparen kann.
- Die Regel hängt am Haushalt ohne Wohnung, nicht am Spieler. Bewohner **ohne Haushalt** bekommen
  weiter nichts, denn Ware gehört einem Haushalt. Im Mini-Viertel gibt es keine.
- Gegessen wird überall, wo man Essen isst, und zusätzlich auf dem Sofa (`meal.eat`), also auch im
  Gemeindezentrum, das immer offen ist.
- `foodbank.take` geht jetzt auch von Hand, unter derselben Grenze wie für Bewohner (50 €).

### Zurück in die Wohnung

- Die geräumte Wohnung hängt am Schwarzen Brett, solange sie leer steht. Kaution und erste Woche
  (213,00 € und 124,25 €, zusammen 337,25 €) sind sofort fällig. Die nächste Miete kommt am ersten
  Zahltag, der mindestens eine Woche später liegt (`Contract::paid_until`).
- Am Brett ist Mieten nie vorgewählt, wie die Jobs: `E` allein gibt kein Geld aus.

### Autopilot

- Ohne Wohnung schläft er in der Notunterkunft, holt Essen an der Tafel, nimmt Jobs an und mietet,
  sobald das Geld reicht. Solange er eine Tafel-Portion trägt, kauft er nichts: Sonst gab
  er im ersten Versuch 283 € für Frühstück und Snacks aus und kam nicht zurück.
- Den Karton holt er nie, und einen Rückstand zahlt er nicht aus den 150 €.
- Er bleibt nach der Räumung an. Der Rückblick öffnet sich dann nicht mehr von selbst (Notiz 0062,
  Punkt 11).

### Zustand

- Neue Ressource `Lodging` (letzte Wohnung, Gebühr offen), im Speicherstand und erst nach einer
  Räumung im Hash. Alte Stände laden weiter. `PlayerStartDef` kennt `no_benefit` und `no_openings`,
  Szenarien die Intents `Autopilot` und `PayArrears`. Beide Schalter gelten den ganzen Lauf und
  werden beim Laden eines Spielstands wieder angewendet (`ScenarioDef::limit_player`).
- Die drei Hashes ohne Spieler (Seed 1, drei Tage, mit und ohne `--nav grid`) sind unverändert.

## Messung

`raeumung_spieler.ron`: kein Geld, keine Sozialleistung, keine freie Stelle. 28 Tage untätig, dann
Autopilot. Seeds 1–12:

| Größe | Gemessen |
| --- | --- |
| Wieder im Vertrag nach der Räumung | 19 Tage (neun Seeds), 21 Tage (drei) |
| Gelegenheitsjobs | 18 oder 19, also 360 oder 380 € |
| Einkäufe | 9,80–12,80 €, bei den drei langsamen 27–29 € |
| Tafel-Portionen | 59–64, alle gegessen |
| Hunger am Stück bei 0 | 1,7–2,0 h; bei drei Seeds 4,4 bis 9,4 h |
| Energie, Blase, Hygiene, Durst am Stück bei 0 | höchstens 2,2 h |
| Spaß am Stück bei 0 | 12–27 h |
| Gesellschaft am Stück bei 0 | 43–93 h |

Er beginnt mit allen Bedürfnissen bei 0. Die langen Hungerzeiten liegen, bei Seed 7 nachgesehen, in
der ersten Nacht: Geräumt wird montags, die Tafel gibt erst dienstags aus, und ohne Geld gibt es bis zum
ersten Job nichts zu essen. Der Test verlangt höchstens 28 Tage, 12 h für die Grundbedürfnisse und
weniger als eine Woche für Spaß und Gesellschaft.

## Alternativen

- **Ihn aus dem Viertel nehmen und neu anlegen:** verliert Kasse, Status und Verweise.
- **Andere leere Wohnungen anbieten:** Neuvermietung gehört zu M5.
- **Zutaten statt fertiger Portionen:** In der Unterkunft steht kein Herd.
- **Automatisch aus dem Rest von 150 € abbuchen:** Dann fehlte Geld zum Essen, ohne dass er gefragt
  wurde.

## Vorläufig, Fragen an Peter

1. **Festgelegt (Peter, 2026-12-31): Volle Zahlung heilt die Kündigung bis zur Räumung,** Bewohner nie.
2. **Am Morgen der Räumung wird noch abgebucht,** wenn es für alles reicht. Empfehlung: so lassen,
   sonst verlöre er die Wohnung mit dem Geld auf dem Konto.
3. **Eingabe im Postfach zahlt sofort,** ohne Rückfrage und auch Teilbeträge. Empfehlung: ausprobieren.
4. **Festgelegt (Peter, 2027-01-01): Tafel ohne Einkommensgrenze für Wohnungslose,** sonst kann er nicht
   sparen.
5. **Eine Portion füllt Hunger um 45,** frisch Gekochtes um 65. Empfehlung: so lassen.
6. **Menge bis zur nächsten Ausgabe** nach der Regel des Vorrats: 8, 8 und am Samstag 11.
   Empfehlung: so lassen.
7. **Mit Wohnung und unter 50 € darf er von Hand zur Tafel.** Vorher konnte das nur der Autopilot.
   Empfehlung: so lassen.
8. **Karton: 10 € einmal,** ohne Frist. Empfehlung: so lassen; Lagerkosten je Tag erst mit mehr Besitz.
9. **Nur wer zu Hause ist, wird in die Unterkunft gebracht.** Empfehlung: so lassen.
10. **Nur die eigene alte Wohnung ist mietbar,** zum alten Preis. Empfehlung: so lassen bis M5.
11. **Mieten dauert fünf Minuten am Schwarzen Brett,** ohne Vermieter. Empfehlung: für M4 reicht das.
12. **Die erste Woche ist vorausbezahlt,** danach gilt der Zahltag. Je nach Wochentag wohnt er also bis
    zu sechs Tage frei. Empfehlung: so lassen, einfacher als anteilige Miete.
13. **Kein Wohnkostenanteil im neuen Vertrag,** wie im ersten. Empfehlung: so lassen.
14. **Der Autopilot kauft nichts, solange er Tafel-Essen trägt,** und holt den Karton nicht.
    Empfehlung: so lassen; für den Karton fehlt ihm der Grund, die Kaution ist wichtiger.
15. **In der ersten Nacht kann er nichts zu essen haben,** denn die Räumung ist montags und die nächste
    Ausgabe dienstags. Empfehlung: so lassen; sonst gäbe die Unterkunft eine Portion aus.
16. **Spaß und Gesellschaft bleiben ohne Wohnung lange leer** (siehe Messung). Empfehlung: beobachten;
    ein Angebot im Gemeindezentrum wäre ein eigenes Issue.

## Folgen

- Code, der `Household::home` liest, muss den Fall ohne Wohnung behandeln.
- Spielstände von vor dieser Notiz laden: sechs Stände geprüft, auch kurz vor und nach einer Räumung.
  Ein Spieler, den es darin nicht mehr gibt, kommt nicht zurück.
- Noch nicht geprüft: ob Peter den Weg versteht. Dafür gibt es `start/tag_vor_der_raeumung.ron`.
- Nicht enthalten: Neuvermietung an Bewohner, Schulden und Gerichtskosten, Lagermiete.
