# 0077 – Pause des Handwerkers in der Werkstatt

- **Status:** vorgeschlagen, ein Punkt festgelegt, zwei vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Issue #220)
- **Ergänzt:** 0025 (Personalessen), 0028 (Handwerker), 0048 (Balancing, Frage 8)
- **Bezug:** 0016 (Bedürfnisse im Tagesablauf), 0030 (E4), 0053 (Dringendes vor der Schicht)

## Kontext

In der Werkstatt gab es nichts zu essen. Die Bereitschaft hält den Hunger des Handwerkers nur auf
seinem Stand, Wege und Reparaturen senken ihn um rund 6 je Stunde. Auswärts essen kostet in der
Schicht 60 Punkte. An langen Tagen oder nach einem Morgen ohne Frühstück fiel der Hunger deshalb
unter 10. Wasser und Toilette fehlten aus demselben Grund und kamen mit #191.

## Entscheidung

**Festgelegt (Peter, 2026-12-31):** Der Handwerker isst in der Werkstatt, sobald sein Hunger unter 30
fällt, und arbeitet danach weiter.

- **Personaltisch in der Werkstatt** (`craft_staff_table`), wie in Bäckerei und Kiosk. Essen dort zählt
  als Schichtzeit (Notiz 0025, E2). Der Ort bleibt abstrakt: keine Pose, kein Modell.
- **Pause vor der Arbeit:** Liegt der Hunger in der Schicht unter `meal_break_below` = 30 und kann der
  Handwerker in der Werkstatt essen, stehen Bereitschaft und Auftrag so lange nicht zur Wahl.
  Trinken und Toilette bleiben darin. Ein zugeteilter Auftrag wartet, die Pause dauert 10 bis 20
  Minuten. Die Zuteilung liefe erst nach 60 Minuten ab.
- **Keine Fahrten zum Essen (vorläufig):** Personalessen in der Werkstatt steht nur in der Schicht zur Wahl oder für
  den, der schon dort ist. Sonst führe er am Wochenende dafür hin, denn es kostet nichts.
- `meal_break_below` steht in `balance.ron`, Abschnitt `maintenance.craft`. 0 schaltet die Pause ab.
- Kein neuer Zustand im Speicherstand.

## Alternativen

- **Nur der Tisch:** Der gewichtete Wurf übergeht das Essen manchmal, und der nächste Auftrag dauert
  dann Stunden. Messung unten.
- **Bereitschaft macht satt:** hilft nicht zwischen zwei Aufträgen und versteckt die Mahlzeit.
- **Mittagspause zu fester Zeit:** bräuchte einen neuen Planblock für eine Rolle und hilft dem nicht,
  der schon hungrig kommt.
- **Dieselbe Beschränkung auch in Bäckerei und Kiosk:** Dort isst das Personal auch außerhalb der Schicht
  (Notiz 0030, E4). Das wäre ein eigenes Issue.

## Messung

Vorher ist main 4b5c5db. `mini_7_tage` auf den Seeds 1–36, die Jahresläufe auf 1–72. „Tage“ zählt die
Tagestiefstwerte des Handwerkers, gelesen alle 5 Minuten.

| | vorher | nachher |
| --- | ---: | ---: |
| **`mini_56_tage_gebraucht`** | | |
| Minuten des Handwerkers mit Hunger unter 10 | 75 | 0 |
| … unter 20 | 3280 | 860 |
| Tage unter 10 / unter 20 / unter 30 | 3 / 40 / 148 | 0 / 21 / 107 |
| tiefster Hunger | 7,1 | 12,4 |
| Mahlzeiten in der Werkstatt, in der Schicht / davor oder danach | – | 36 / 25 |
| Fahrten zur Werkstatt in der Freizeit | 28 | 26 |
| rote Seeds | 5, 43, 57 | 5, 43, 57 |
| Geldmenge je Woche | 11.002 bis 12.333 € | 11.058 bis 12.331 € |
| **`mini_56_tage`** | | |
| Minuten mit Hunger unter 20 | 325 | 150 |
| Tage unter 20 / unter 30 | 7 / 63 | 3 / 56 |
| Mahlzeiten in der Werkstatt, in der Schicht / davor oder danach | – | 6 / 13 |
| Fahrten zur Werkstatt in der Freizeit | 0 | 0 |
| rote Seeds | keiner | keiner |
| Geldmenge je Woche | 12.273 bis 12.344 € | 12.273 bis 12.344 € |
| **`mini_7_tage`** | | |
| rote Seeds | keiner | keiner |

- **Der Fehler aus #220 war auf main nicht mehr rot.** Seit den Notizen 0022, 0057 und 0067 verlaufen die
  Läufe anders; die Seeds 23 und 28 halten alle Erwartungen ein. Die Lücke bestand weiter: Auf drei
  Seeds fiel der Hunger noch unter 10, höchstens 30 Minuten am Tag.
- **Rot bleiben drei Seeds, vorher wie nachher:** Reparaturzeit 74,6 bis 76,2 statt höchstens 72 Stunden,
  gemeldet jeweils am Freitagmorgen, `landlord_a` reagiert nach 24 Stunden (Notizen 0048 und 0057).
  Mit dem Essen hat das nichts zu tun, die Schwelle bleibt.
- **Die 26 Freizeitfahrten gab es schon.** Er trinkt dort oder geht zur Toilette. Bei
  einem kaputten oder lange belegten Objekt zu Hause lässt Notiz 0028 (Nachtrag zu #190) das zu; einzeln
  nachverfolgt sind sie nicht. Allein zum Essen fährt er nie, das schließt die Regel aus.
- **Nur der Tisch, ohne Pause** (`meal_break_below: 0`): In `mini_56_tage_gebraucht` sind die Zahlen
  dieselben, denn solche Tage sind dort selten. Am nachgestellten langen Tag (vier Aufträge, Beginn mit
  Hunger 18, 24 Seeds) fällt der Hunger ohne die Pause auf 11 Seeds unter 10, auf einem 203 Minuten
  lang. Mit ihr bleibt er auf den sechs geprüften Seeds darüber. Dafür ist die Regel da.
- **Geldbänder** (Notiz 0048): Beide halten, die Grenzen bleiben. Die Pause ändert keinen Geldstrom.
- **Rechenaufwand:** `last_300` über zwei Tage braucht 18,51 statt 18,48 Mrd. Instruktionen (+0,2 %).

Neue Hashes (Seed 1, `--days 3`): `8377aa9fafa35870`, `cbf8899abb5f53a9`, `cd020f59900486f4`. Bisher
`8a235a93f1df4bcd`, `5d6c1aecf701ea98`, `3ce23a5213ab9001`. In den drei Tagen ändert sich kein
Tagesablauf, nur das Objekt kommt dazu. Kein Snapshot ändert sich.

## Folgen

- In der Vorlage `kasse_uebernehmen` stehen an Tag 20 andere Kunden an. Die Aufnahmeserie `kasse.txt` zeigt
  jetzt den Kunden um 08:49:15 (*Nachtrag:* seit Notiz 0081 die Kundin um 08:34:08).
- Ein Auftrag beginnt nach einer Pause bis zu 20 Minuten später.
- Alte Spielstände laden, der Tisch wird dabei aufgestellt.

Tests (`city_sim`): `hungry_craftsman_eats_in_the_workshop_before_the_next_job` (vier Aufträge, Beginn mit
Hunger 18, Seeds 1–6; ohne den Tisch liegt der Hunger länger als 120 Minuten unter 10),
`meal_break_comes_before_work_below_the_threshold`, `workshop_meal_is_no_reason_to_drive_there_off_duty`.

## Fragen an Peter

1. **Vorläufig, Frage an Peter: Fährt er in der Freizeit nicht extra zum Essen in die Werkstatt?**
   Empfehlung: ja. Wer nach Feierabend noch dort ist, darf essen.
2. **Vorläufig, Frage an Peter: Soll diese Beschränkung auch für Bäckerei und Kiosk gelten?**
   Empfehlung: eigenes Issue. Es änderte den Alltag von vier Bewohnern.
