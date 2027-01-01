# 0039 – Wegkosten über Außenabschnitte und Treppenlauf

- **Status:** vorgeschlagen
- **Datum:** 2026-12-21
- **Phase:** 3 (M3, Issue #115, vor 3.4)
- **Bezug:** 0004 (Raster-Navigation), 0006 (Ortsgraph), 0016 (Bedürfnisse im
  Tagesablauf, Personalräume), 0025 (Kasse, E2 Personalessen), 0033
  (Graubox, Podesttreppe), 0034 (Brücke, Kantenwege in LOD 2)

## Kontext

Jede Kante des Ortsgraphen kostet die Strecke Mittelpunkt → Portal →
Mittelpunkt (`compute_portal_cost` in `city_content`, Notiz 0006). Seit 3.3
läuft eine Kapsel in LOD 2 genau diese Strecke (`city_nav::motion`), und 3.4
soll in LOD 0 dieselbe Zeit brauchen. Zwei Stellen passten nicht dazu:

- **Lange Außenzonen.** Die `main_street` war 66 m lang, ihr Mittelpunkt lag bei
  x = 33. Der Bäcker aus Haus A zahlte für 7 m Querung bei x = 11 rund 48 m
  (380 + 382 Ticks) und lief in 3D sichtbar zur Straßenmitte und zurück
  (Notiz 0034). Der Bäcker aus Haus B zahlte dagegen für 21 m nach Westen nur
  5 m, weil die Mitte vor seiner Haustür lag. Der Hof (44 m) war eine
  Abkürzung von Haus A nach Haus B.
- **Treppen.** Eine Treppenkante zahlte nur die Stockwerkshöhe (3 m, 80 Ticks).
  Gelaufen wird die zweiläufige Podesttreppe aus 3.1a (Notiz 0033).

Das Issue legt fest, dass das Modell Mittelpunkt → Portal → Mittelpunkt
bleibt. Peter hat F7 entschieden: korrigieren vor 3.4.

## Entscheidung

- **Außenzonen sind Abschnitte von höchstens 22 m.** In `mini` ist die Straße
  in drei Abschnitte geteilt (`main_street_west`, `main_street` in der Mitte
  mit dem bisherigen Mittelpunkt, `main_street_east`), der Hof in zwei
  (`backyard` hinter Haus A, `backyard_east` hinter Haus B). Die Grenze der
  Gehwege `sidewalk_d`/`sidewalk_e` liegt jetzt bei x = 22 m statt 23 m. Alle
  elf Außenzonen sind 22 m lang; die Grenzen bei x = 22 und 44 m liegen in
  allen Reihen übereinander (Gehweg Nord, Fahrbahn, Gehweg Süd; der Hof hat
  nur die Grenze bei x = 22 m). Verbunden sind die Abschnitte über
  `Sidewalk`-Portale in der Mitte der gemeinsamen Kante, wie die Außen-Chunks
  des Projektplans. Bestehende Schlüssel bleiben und werden nur kleiner;
  Verweise und Speicherstände brauchen keine Migration.
- **Treppen zahlen die Lauflänge.** `city_nav::STAIR_PATH_METERS_PER_FLOOR =
  6,5 m` je Stockwerk: zwei Läufe zu je √(2,2² + 1,5²) ≈ 2,66 m und die Querung
  des Podests von Laufmitte zu Laufmitte (1,2 m), zusammen 6,53 m, abgerundet.
  Eine Treppenkante kostet damit 173 statt 80 Ticks (86,5 s statt 40 s). Die
  gemeinsame Funktion `stairs_path_meters` nutzen `compute_portal_cost` und
  `motion::portal_cost_ticks`, sodass der Abgleich in `city_scene`
  (`edge_cost_matches_execution`) nur eine Formel kennt. Ein Test in
  `city_graybox` (`stair_path_constant_matches_geometry`) hält die Konstante an
  Auftritten, Steigungen und Laufbreite der Treppe fest.
  `FLOOR_HEIGHT_METERS` bleibt die Höhe der Stockwerke für Graubox und
  Darstellung.
- **Gleich teure Routen bleiben deterministisch.** Nach der Teilung kosten Gehweg
  längs, Fahrbahn längs und Querung 352, 352 und 80 Ticks, viele Wege haben
  mehrere gleich teure Routen. `find_route` entscheidet über `(Kosten,
  PlaceId)` und legt den Vorgänger bei der ersten Entspannung fest. Kein Weg
  zwischen zwei Orten, die selbst keine Straßen- oder Hofabschnitte sind, läuft
  längs über zwei Fahrbahn- oder zwei Hofabschnitte; die Straße wird gequert,
  längs geht es über die Gehwege. `no_route_walks_along_the_roadway` sichert
  das, damit ein künftiger Umbau nicht still umroutet.
- **Abnahme im Code:** Der Snapshot `mini_edge_costs` (`city_content`) hält
  alle Kanten von `mini` mit Kosten fest; `baker_route_costs` den Bäcker-Weg.

Wirkung auf den Bäcker-Weg Schlafzimmer → Backstube:

| Bäcker | vorher | nachher |
| --- | ---: | ---: |
| `a_flat_5` (Haus A, 2. OG) | 1344 Ticks = 11,2 min | 927 Ticks = 7,7 min |
| `b_flat_4` (Haus B, 2. OG) | 1044 Ticks = 8,7 min | 1279 Ticks = 10,7 min |

Haus A kommt 3,4 bis 5,1 min schneller an Bäckerei und Kiosk und läuft 0,8 bis
2,4 min länger zur Tram. Haus B läuft zu jedem Ziel 0,7 bis 2,8 min länger,
Haus C ist 5 min schneller an der Tram. Der längste Weg Wohnung ↔ Ziel steigt
von etwa 12 auf etwa 13 Minuten.

## Alternativen

- **Kostenmodell Portal zu Portal (F7 b):** ein Graph über Kanten statt Orte,
  der Weg zahlt die Strecke von Tür zu Tür. Genauer, aber ein größerer Umbau
  von `city_nav::graph` und dem Planer. Im Issue ausdrücklich nicht Teil.
- **Neue Schlüssel `main_street_1..3`, `backyard_1..2`:** wäre eine Umbenennung
  bestehender IDs. Auf die Wegwahl hätte sie keinen Einfluss, das Ergebnis der
  Längswege ist von den Namen unabhängig.
- **Grenze d/e bei 23 m lassen:** `sidewalk_d` bliebe 1 m über der Grenze; die
  Kosten unterscheiden sich um höchstens 8 Ticks. Mit 22 m liegen alle Reihen
  übereinander.
- **Treppe exakt (6,525 m, 174 Ticks) oder mit eigenem Tempo fürs Podest:**
  `const` kann keine Wurzel ziehen, die Graubox rundet die Steigungen ohnehin
  auf mm, und der Unterschied liegt bei 1 bzw. 13 Ticks je Stockwerk.

## Folgen

- **Restabweichung auf der Treppe:** Der Weg vom Standpunkt im Treppenhaus zum
  Antritt und vom Austritt zum Standpunkt bleibt unbezahlt (`horiz` = 0, grob 2
  bis 3 m je Seite). In LOD 0 ergibt das auf einer Treppenkante etwa 1,6 m/s
  (bei 1:12 gerechnet, seit Notiz 0038 das 1,25-Fache). Eine Regel dafür gehört
  zur Tempo-Tabelle aller Kanten in 3.4.
- **Wirkung auf die kalibrierten Szenarien (gemessen, Release, Seeds 1–36,
  `mini_7_tage`, `maengel_7_tage`, `maengel_14_tage`, `ohne_geld_14_tage`):**
  vor #115 0 von 144 Läufen rot, nur mit der Treppe (Binary und Content von
  Commit 2) 4, mit Treppe und Abschnitten 11. Die Mengen sind nicht
  ineinander enthalten: Die vier Läufe nur mit der Treppe sind `mini_7_tage`
  Seed 19 (Schichtzeit Handwerker, 89 %), `maengel_7_tage` Seed 23
  (Schichtzeit Verkäufer, 90 % gerundet), `maengel_14_tage` Seed 17 (Durst
  eines Pendlers) und `ohne_geld_14_tage` Seed 20 (Durst eines Verkäufers);
  drei davon sind mit den Abschnitten wieder grün. Neun der elf sind die
  Regel „Schichtzeit“ der beiden Verkäufer aus Haus B (88–90 % statt
  mindestens 90 %): Sie gingen in der Schicht zum Trinken und zur Toilette
  nach Hause, und der Weg Kiosk ↔ Wohnung ist für `b_flat_1` 1,2 min und für
  `b_flat_6` 2,8 min länger (Treppe und Gehweg statt Straßenmitte). Schon
  vorher lag ihr Minimum über die Seeds 1–36 nur bei 91–92 %. Zwei Läufe
  verletzten „kritische Bedürfnisse“ (`maengel_14_tage`):
  - Seed 14, Pendler aus `c_flat_1`, Hygiene: Der Küchenhahn der Wohnung ist
    im Szenario ausgefallen. Am Fr 06:38 gewinnt im gewichteten Wurf
    `faucet.drink` im Bad der Notunterkunft (9 min Weg, Anteil 0,22) vor der
    Dusche (0,43), um 06:50 das Kochen zu Hause vor der Dusche (0,55). Er
    fährt 07:38 ohne Dusche zur Arbeit; die letzte Dusche war Do 06:33. In der Schicht liegt Hygiene
    bis 11:30 länger als 120 min unter 10.
  - Seed 17, Handwerker aus `a_flat_5`, Hunger: Mi nach der Arbeit direkt
    ins Bett, Do 06:00 gewinnt die Dusche (0,39) vor dem Kochen (0,31),
    danach steht `food.cook` nicht mehr zur Wahl. Er geht mit Hunger 21 zur
    Arbeit; in den harten Arbeitsblöcken gibt es kein Essen, Hunger liegt
    bis 16:20 unter 10.

  Beide hängen an gewichteten Würfen (Seed 14 an zweien, Seed 17 an einem)
  und nicht unmittelbar an einer Wegzeit; die Wegkosten verschieben, welche
  Würfe fallen. Vermutlich bestand die Fragilität schon vorher (eine
  verpasste Dusche bzw. ein verpasstes Frühstück vor einer langen Schicht
  reicht); die Läufe vor #115 sind dafür nicht verfolgt.
- **Nachkalibrierung: Wasserhahn und Toilette im Kiosk-Lager**
  (`kiosk_staff_faucet`, `kiosk_staff_toilet`), wie im Pausenraum der
  Bäckerei. Das kehrt die Alternative aus Notiz 0016 um („probiert, nicht
  nötig“) und ist eine inhaltliche Entscheidung. **Festgelegt (Peter,
  2026-12-21):** übernommen. Ohne sie blieben 11 von 144 Läufen rot. Die Schwelle 90 % und die Wertung des Personalessens (Notiz
  0025, E2) bleiben, Toilette und Trinken zählen weiter nicht als
  Schichtzeit; sie dauern im Lager nur wenige Minuten. Danach sind alle 144
  Läufe grün, auch die Seeds 14 und 17 (dort laufen die Tage danach
  anders, die Würfe fallen nicht mehr so). Die Schichtzeit der
  Verkäufer liegt über die Seeds 1–36 bei mindestens 94 % (Mittel 98,6 %
  statt 95,5 % vor #115). `heizung_reparatur` und `last_300` (je Seeds 1–36)
  bleiben grün, `baeckerei_ohne_personal` ist wie vorher auf allen Seeds rot
  (Öffnungszeit, gewollt). Die längste Reparatur in `maengel_14_tage` dauert
  53,1 h (vorher 49,8 h, Grenze 72 h); Messtabelle im PR.
- **Knappe Abstände nachher:** `weekend_worst_case_sparsam_within_72_hours`
  misst für `c_flat_2_stove` 71,1 h bei einer Grenze von 72 h (vorher 70,9 h).
  Die Tagesminima der Bedürfnisse (`min_bedarf`, ohne Dauer) liegen teils
  näher an den Grenzen der Regel „kritische Bedürfnisse“: Hygiene in
  `ohne_geld_14_tage` 7,9 → 4,2 und in `maengel_14_tage` 5,7 → 4,5 (Minimum
  über die Seeds), in `last_300` Hunger 4,2 → 3,3 und Hygiene 0,0 an Tag 8
  der Seeds 19 und 31 (vorher nirgends unter 1; `last_300` prüft Hygiene
  nicht). Durst unter 3 in `last_300` dagegen auf 2 statt 8 Seeds.
  *Nachtrag (#132, Notiz 0053):* Über die Seeds 1–36 sind es höchstens gut 71 h,
  davon 68 h Warten auf Reaktion und Montag. Ein einzelner Auftrag bleibt unter
  72 h, ein zweiter am selben Montag nicht. Ob „sparsam“ auf 20 h sinkt,
  entscheidet Peter.
  *Nachtrag (#132):* **Festgelegt (Peter, 2027-01-01):** „sparsam“ reagiert nach 20 h. Der Herd von Freitag
  10:30 ist damit am Samstag repariert, nach höchstens 23,4 h. Der Test nimmt jetzt den neuen schlimmsten
  Zeitpunkt, 14:30: höchstens 67,2 h. Grenzen der Regel in Notiz 0053, Frage 3.
- Tagesabläufe, Tages-Hashes und der Graubox-Snapshot ändern sich einmalig (524
  statt 521 Boxen). Die `PlaceId`s verschieben sich ab `bakehouse`, weil die
  drei neuen Schlüssel alphabetisch einsortiert werden; die Reihenfolge der
  alten Orte untereinander bleibt.
- Neue Viertel sollten ihre Außenzonen ebenso teilen. Eine Warnung des
  Validators („Außenzone länger als 22 m“) ist möglich, aber nicht Teil von
  #115; für `mini` prüft `outdoor_sections_at_most_22_m`.
- 3.2 (`city_nav_grid`) bekommt je Abschnitt eine Kachel, verbunden über die
  neuen `Sidewalk`-Portale. Für 2.15 (Pfand) gibt es 11 statt 8 Außenzonen; die
  Hofhälften passen zu den Parzellen von Haus A und B.
