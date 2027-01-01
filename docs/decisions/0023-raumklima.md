# 0023 – Raumklima: Temperatur je Raum, Heizung und Komfort

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 2a (M2, Aufgabe 2.7, Issue #53)
- **Ergänzt durch:** 0045 (eigener Zähler der Erkältung, Weckreiz), 0022 (`bed.sleep` weckt
  auch bei Hygiene unter 10), 0024 und 0050 (kein neuer Weckreiz für Mehrpersonen-
  Interaktionen und den Spieler von Hand), 0028 (Verschleiß und Reparatur)

## Kontext

Das Raumklima ist das erste Glied der Kette „Heizungsausfall“ (Projektplan,
Durchspiel „Heizungsausfall im Winter“): Auskühlung, dann Mängelmeldung (2.8),
Zufriedenheit und Mietminderung (2.10), Erkältung und Krankmeldung (2.11). Die
Schnitt-Tabelle des Umsetzungsplans reduziert es auf eine Temperatur je Raum,
eine feste Jahreszeit (Spätherbst) und eine feste Tageskurve der
Außentemperatur aus `balance.ron`. Bisher gab es weder eine Heizquelle als
Objekttyp noch eine Wirkung von Räumen auf Bedürfnisse; `comfort` hatte die
Abbaurate 0.

Festlegungen aus dem M2-Überblick (#61, Abschnitt 3, jeweils die Empfehlung):

- **9:** keine Energiekosten nach Verbrauch; Heizung kostet in M2 nichts
  (Nebenkostenpauschale in 2.9).
- **19:** Erkältung nutzt einen Expositionszähler, der unter 16 °C steigt und
  in Wärme langsam sinkt; ausgelöst bei 8 Stunden. Das Auslösen und das
  Absinken baut 2.11; hier entsteht nur die Zählung.
- **23:** `balance.ron` hat Abschnitte; 2.7 ergänzt den Abschnitt `climate`.
- **24:** Die Simulation liest die Jahreszeit im MVP nicht. Die
  Außentemperatur kommt allein aus der Tageskurve; der Kalender bleibt.
- **31:** Eine Heizquelle je Wohnung heizt alle Räume der Einheit; die
  Temperatur gibt es je Raum. Validator-Regel 4 verlangt sie als Pflichtobjekt.

## Entscheidung

**Content**
- Neuer Objekttyp `radiator` (Heizkörper, Tag `heating`) mit den
  Zustandsfeldern `on`, `target_temp` (21 °C) und `broken` sowie einem
  Verschleißprofil, das erst 2.8 auswertet. Er bietet noch keine Interaktion
  an (`heating.adjust`, `heating.bleed`, Reparatur folgen mit 2.8). Die
  Registry verlangt von jedem Objekttyp mit Tag `heating` die Felder `on`
  (`Bool`) und `target_temp` (`Float`, 5–30 °C).
  *Nachtrag:* Verschleiß und Reparatur gibt es seit Notiz 0028. `heating.adjust` und
  `heating.bleed` sind nicht gebaut und bleiben für später.
- Platziert in allen 15 Wohnungen, in Bäckerei, Kiosk und Gemeindezentrum
  (je einer, im ersten Raum der Einheit). Treppenhäuser, Keller und das
  Maklerbüro bleiben unbeheizt. In `validation.ron` ist die Heizquelle jetzt
  ein Fehler statt einer Warnung.
- `balance.ron`, Abschnitt `climate` (eigenes Untermodul
  `city_content::balance::climate`, Serde-Standardwerte, alle Befunde im
  sammelnden Validator):
  - `start_temp` 20 °C für alle Innenräume beim Bevölkern;
  - `outside_curve`: 24 Stützpunkte, je volle Stunde ab 00:00, Spätherbst
    (2,2 °C um 06:00 bis 8,8 °C um 14:00), linear interpoliert, nach 23:00
    zurück zu 00:00;
  - `heating_rate_per_hour` 1,0 und `heat_loss_per_hour` 0,055 als Anteil der
    Differenz pro Spielstunde (höchstens 12, damit ein Schritt nie
    überschießt);
  - `comfort`: unter 16 °C zusätzlich 6 Komfort pro Stunde, unter 18 °C 1,5.
- Wärmeverlust je Gebäude oder Raum: optionales Feld `heat_loss_per_hour` an
  `BuildingDef` und `RoomDef` (Raum vor Gebäude vor Standardwert). Haus C
  dämmt schlechter (0,08). Bauelemente wie Fenster gibt es im MVP nicht; die
  Fenster aus Notiz 0033 sind reine Geometrie ohne Zustand und ohne Einfluss
  auf die Temperatur.

**Fortschreibung** (`city_sim::climate`, Ressource `RoomClimate`, im Hash)
- Alle 5 Spielminuten an absoluten Ticks (`SimTime::NEEDS_PERIOD`), in
  `SimSet::Periodic` nach Tagesplanung und Wochentakt.
- Ein Innenraum nähert sich der Solltemperatur, wenn eine Heizquelle seiner
  Einheit läuft (`on`) und nicht `broken` ist; sonst der Außentemperatur mit
  seinem Wärmeverlust. Bei mehreren laufenden Heizquellen in einer Einheit
  gilt die mit der kleinsten `ObjectId`.
- Diskret exponentiell: `T += (Ziel − T) · Rate / 12` je Schritt. Keine
  `exp`-Aufrufe, damit das Ergebnis auf jeder Plattform bitgleich ist.
- Außenzonen und Außenwelt haben immer die Außentemperatur.
- Kalibrierung: Eine Wohnung mit 21 °C, deren Heizung um 22:00 ausfällt, hat
  um 07:00 knapp 14 °C (Projektplan: „über Nacht von 20 °C auf 14 °C“); in
  Haus C ist es gut 2 °C kälter. Wieder angeschaltet heizt sie in knapp zwei
  Stunden von 14 °C auf 20 °C.

**Wirkung auf Agenten**
- **Nur in Innenräumen** (`PlaceCategory::Room`). Der Plan spricht von der
  Raumtemperatur; draußen und in der Außenwelt wären Pendler sonst jeden Tag
  acht Stunden „unter 16 °C“, und 2.11 würde bei allen Erkältungen auslösen.
  Kälte draußen (unter 0 °C ohne Winterkleidung) ist ein eigener Auslöser in
  2.11. *Nachtrag:* Er entfällt im MVP (#57).
- **Abbauraten-Modifikatoren je Agent** (`needs::NeedModifiers`, im Hash):
  je Quelle (`ModifierSource`, nur anhängen) und Bedürfnis ein Faktor und ein
  Zuschlag pro Stunde, `rate = grundrate · factor + extra_per_hour`. Komfort
  braucht den Zuschlag (Grundrate 0), Status-Effekte in 2.11 den Faktor. Alle
  Leser der Bedürfnisse rechnen mit diesen Raten (Aktionswahl, Start, Ende
  und Abbruch von Interaktionen, Weckreiz und Bedingungen von Untertasks in
  Schätzung und Ausführung, `SimWorld::needs_now`).
- Jede Änderung läuft über `needs::set_rate_modifier`: Bedürfnisse zuerst mit
  den alten Raten und den Gewinnen der laufenden Interaktion bis jetzt
  fortschreiben, dann die neuen setzen. So bleibt `needs_at` exakt.
- Neu bestimmt wird der Modifikator beim Betreten eines Orts (Ankunft auf
  jeder Reiseetappe, `place_agent`) und nach jeder Fortschreibung des Klimas
  in `AgentId`-Reihenfolge. Ändert sich die Stufe nicht, passiert nichts.
- **Weckreiz:** Nach einer Ratenänderung wird der Weckreiz einer laufenden
  Interaktion mit `wake_below` neu berechnet. Er kann sie nur **verkürzen**
  (frühestens auf den nächsten Tick), nie verlängern. Das gezogene Ende und
  der Wecker vor der Schicht bleiben Obergrenzen, und `ActiveInteraction`
  braucht kein zusätzliches, gehashtes „Ende ohne Weckreiz“. Heute steht
  Komfort in keinem `wake_below`; der Weg ist für 2.11 (Energie ×1,25) da.
- **Kälte-Exposition** (`ClimateExposure`, im Hash): Zeit in Innenräumen
  unter 16 °C und wache Zeit unter 18 °C (ohne Interaktion mit Tag `sleep`),
  in Ticks. Gezählt wird je 5-Minuten-Takt am Ort zum Taktzeitpunkt, als
  Stichprobe. Die Zähler steigen nur; Absinken in Wärme (Festlegung 19) und
  Tageswerte bauen 2.10 und 2.11 darauf auf.

**Report** (`city_headless`): je Wohnung und Tag Minimum und Mittel der
Temperatur (Mittel der Räume, 10-Minuten-Raster) und Stunden unter 16 °C,
dazu die Außentemperatur je volle Stunde. CSV: `temp_min_wohnung`,
`temp_mittel_wohnung`, `stunden_unter_16_wohnung`, `aussentemperatur`.

## Alternativen

- **Jahreszeit aus dem Kalender:** `SimTime::season` durchläuft in 56 Tagen
  alle vier Jahreszeiten; das MVP spielt fest im Spätherbst. Verworfen
  (Festlegung 24).
- **Heizung je Raum:** mehr Objekte, mehr Ausfälle, schwierigeres Balancing.
  Verworfen (Festlegung 31).
- **Exakte Exposition wie bei den Bedürfnissen** (Fortschreibung bei jedem
  Orts- und Schlafwechsel): Sie bräuchte zusätzliche Haken an Start und Ende
  jeder Interaktion. Die Schwellen von 2.10 und 2.11 liegen bei Stunden; die
  5-Minuten-Stichprobe reicht und ist im Ereignissprung identisch.
- **Modifikator nur im 5-Minuten-Takt:** Ein Agent, der zwischen zwei Takten
  den Raum wechselt, behielte bis zu 5 Minuten die alte Rate. Die Abnahme
  verlangt den Wechsel „ab diesem Tick“. Verworfen.
- **Weckreiz auch verlängern:** bräuchte das ursprüngliche Ende ohne
  Weckreiz als zusätzlichen Zustand. Heute ohne Abnehmer, daher vorerst
  verworfen; nachzuholen in 2.11 (siehe Folgen).
- **`exp` für die Annäherung:** Ergebnis hängt von der libm der Plattform
  ab. Verworfen.

## Folgen

- Der Zustands-Hash ändert sich (Raumklima, Modifikatoren, Exposition). Die
  Tagesabläufe in den Snapshots ändern sich nicht: Alle bewohnten Räume sind
  beheizt; unbeheizte Treppenhäuser kühlen aus, und der kurze Weg hindurch
  kostet kaum Komfort. In `mini_7_tage` bleiben Aufgaben, Abbrüche und Geld
  gleich; nur der minimale Komfort im Report sinkt durch diese Wege um bis zu
  2,4 Punkte pro Tag (Tag 3: 100,0 → 97,6).
- `mini_7_tage` und der Determinismus-Check bleiben grün. Die Tests in
  `city_sim::climate` decken die Abnahme ab, darunter „Auskühlung über
  Nacht“, Ereignissprung über 3 Tage mit einer Heizung, die zwischen zwei
  Takten ausfällt, und die Modifikatoren aller Bewohner zu beliebigen Ticks.
- Testhilfe `SimWorld::set_object_flag` (Feature `test-hooks`), bis 2.8
  Ausfälle über Verschleiß erzeugt.
- Offen für später: Heizung regeln und entlüften, Verschleiß und Ausfall
  (2.8); Energiekosten (2.9, Pauschale); Unterkühlung ist im MVP gestrichen.
  Unbeheizte Treppenhäuser liegen nach wenigen Tagen nahe der
  Außentemperatur; ob sie Wärme von den Wohnungen bekommen sollen, klärt das
  Balancing (2.12).
- Offen für 2.11: Der Weckreiz wird nach einer Ratenänderung nur vorgezogen.
  Sobald eine Rate wieder sinken kann und ein betroffenes Bedürfnis in einem
  `wake_below` steht (etwa Energie ×1,25 endet), endet die Interaktion sonst
  zu früh. Dann speichert `ActiveInteraction` das Ende ohne Weckreiz als
  gehashten Zustand, und der Weckreiz wird in beide Richtungen neu
  berechnet. Heute wirkt das nicht: `wake_below` hat nur `bed.sleep` mit
  Hunger, Durst und Blase, und das Raumklima ändert nur Komfort.
  *Nachtrag:* Notiz 0045 (#57) löst das mit einer Ladeprüfung: Status-Effekte
  dürfen keine Abbaurate ändern, deren Bedürfnis in einem `wake_below` steht.
