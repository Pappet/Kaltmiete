# Viertel

Ein `DistrictDef` je Datei. `city_content` lädt alle `*.ron` dieses Ordners
(`Registry::load_dir`), baut daraus den Ortsgraphen (Notiz 0006) und prüft
Verweise auf Objekttypen und Rollen (Notiz 0010).

| Datei | Inhalt |
| --- | --- |
| `mini.ron` | Mini-Viertel „Ackerstraße“ für M1–M5 (Umsetzungsplan 1.2) |

## Mini-Viertel „Ackerstraße“

Draufsicht, Norden oben, schematisch (nicht maßstäblich). Rasterzellen sind
0,5 m groß; die Häuser sind 20 × 12 m groß, die Straße („Ackerstraße“) ist
66 m lang. Alle Außenzonen sind Abschnitte von 22 m (Issue #115, Notiz 0039):
Die Straße besteht aus drei Abschnitten (`main_street_west`, `main_street`
in der Mitte, `main_street_east`), der Hinterhof aus zwei (`backyard` hinter
Haus A, `backyard_east` hinter Haus B), die Gehwege je Straßenseite aus drei.
Die Grenzen liegen bei x = 22 m und x = 44 m, in allen Reihen übereinander
(Gehweg Nord, Fahrbahn, Gehweg Süd; der Hof hat nur die Grenze bei x = 22 m;
die Skizze zeichnet die Südseite breiter); die Abschnitte sind über
`Sidewalk`-Portale verbunden. Wegkosten laufen über den Mittelpunkt jeder
Zone, deshalb quert der Weg die Straße an der Stelle, an der er sie betritt.

```text
 y (Zellen)
 -40 ┌─ Hof West (backyard) ──┬ Hof Ost (backyard_east) ┐
 -24 ├──────── Haus A ───────┐ ├──────── Haus B ───────┐ ┌──────── Haus C ───────┐
     │ 3 Etagen + Keller     │ │ 4 Etagen              │ │ 2 Etagen              │
     │ EG: a_flat_1, a_flat_2│ │ EG: Maklerbüro, Kneipe│ │ EG: c_flat_1, c_flat_2│
     │     (Bruchbude)       │ │ 1.–3.: b_flat_1..6    │ │ 1.: c_flat_3 (leer)   │
     │ 1.–2.: a_flat_3..6    │ │                       │ │                       │
   0 ├──── sidewalk_a ───────┴─┴──── sidewalk_b ───────┴─┴──── sidewalk_c ───────┤
   6 │ main_street_west       │ main_street (Mitte)     │ main_street_east       │
  20 ├──── sidewalk_d ──────────────┬──── sidewalk_e ─────────┬──── tram_stop ───┤
  26 │ Bäckerei │Backstube│ │ Kiosk │ │ Saal      │ Tafel     │    Tram 15/20 min
     │ (Laden)  │         │ │       │ │ (Gemeinde-│ (Di/Do/Sa)│    → outside_work
  40 │          │Pausen-  │ │Lager  │ │  zentrum) │           │    → wholesale
     │          │raum     │ │       │ ├ Notunter- ┼ Bad ──────┘
  52 │          └─────────┘ └───────┘ │ kunft     │
     └─────────                       └───────────┘
```

- **Häuser A–C** haben je ein Treppenhaus pro Etage (`{h}_stairs_{n}`,
  öffentlich). Es hat eine Tür zum Gehweg und, bei A und B, eine zu ihrer
  Hälfte des Hinterhofs.
  Wohnungen öffnen ins Treppenhaus. Normale Wohnungen haben Wohnraum (Herd,
  Wasserhahn, Sofa, Fernseher), Schlafzimmer (ein Bett je Bewohner) und Bad
  (Toilette, Dusche). Alle Räume sind `HouseholdOnly`.
- **Bruchbude des Spielers** (`a_flat_2`): ein Zimmer mit Bett, Herd und
  Wasserhahn, dazu ein Bad mit Toilette, aber ohne Dusche. Duschen kann er im
  Waschraum des Gemeindezentrums.
- **Leere Wohnung** (`c_flat_3`): Küche und Bad sind eingerichtet, dazu ein
  Bett als Pflicht-Schlafplatz (Validator-Regel 4, Notiz 0020); Wohnmöbel
  fehlen. Sie wird in M5 verkauft.
- **Bäckerei** (Mo–Sa 07:00–13:00, Betrieb `bakery`): Der Laden hat zwei
  Theken, eine für jeden der beiden Bäcker (Notiz 0026, O8), zwei Auslagen
  und zwei Stehtische. Backstube (zwei Öfen) und Pausenraum sind
  `StaffOnly`; die Backstube hat eine eigene Tür zum Gehweg, damit Personal
  vor Ladenöffnung und sonntags hineinkommt. Beide Bäcker können so vor
  07:00 und am Sonntag (06:00–11:00, Laden zu) gleichzeitig backen. Die
  Öffnungszeit endet mit der Bäckerschicht (Notiz 0026, O1).
- **Kiosk** (Mo–Sa 08:00–18:00, Betrieb `kiosk`) mit zwei Theken, eine für
  jeden der beiden Verkäufer, zwei Auslagen, zwei Stehtischen und
  `StaffOnly`-Lager. Im Lager stehen die zwei Personaltische, ein
  Wasserhahn und eine Toilette fürs Personal (`kiosk_staff_faucet`,
  `kiosk_staff_toilet`, seit #115, Notiz 0039), wie im Pausenraum der
  Bäckerei.
- **Betriebe** (2.5, Notiz 0026): Bäckerei und Kiosk verweisen mit
  `business` auf einen Typ in `content/businesses.ron`. Für Kundschaft sind
  sie nur offen, solange Personal im Dienst ist; Bestand, Lieferung bzw.
  Backen und Ladenschluss gelten nur für sie. Das Maklerbüro hat keinen
  Verweis und bleibt bei seinen Öffnungszeiten.
- **Kneipe** (Di–So 16:00–23:00, Betrieb `pub`, Notizen 0105 und 0107) im Erdgeschoss von Haus B, rechts
  vom Treppenhaus: Gastraum mit Tresen, zwei Bestellplätzen, Schlange und zehn Stühlen, dahinter ein
  `StaffOnly`-Lager mit Personaltisch, Wasserhahn und Toilette und ein Gäste-WC. Das WC hat die
  Öffnungszeit des Gastraums, sonst hielte die Aktionswahl es auch für erreichbar, wenn zu ist. Der Wirt
  (`a_flat_5`) arbeitet Di–Do, die Bedienung (`b_flat_4`) Fr–So.
- **Gemeindezentrum:** Saal, Tafel (Di/Do/Sa 10:00–14:00) mit zwei
  Ausgaben ohne Personal (`food_bank_counter_1/_2`, Notiz 0027),
  Notunterkunft mit vier Betten und Bad. Schlafsaal und Bad der
  Notunterkunft sind `HomelessOrLacking` (Notiz 0027, ersetzt
  `HomelessOnly` aus Notiz 0017): offen für Wohnungslose und Personal und
  für Haushalte, denen zu Hause etwas fehlt oder kaputt ist. Der Schlafsaal
  erlaubt Aufenthalt bei zu wenig heilen Betten (`stay: sleep_place` je
  Mitglied) und Durchgang ins Bad bei fehlender Toilette oder Dusche
  (`pass`); das Bad erlaubt Aufenthalt bei fehlender Toilette oder Dusche.
  Hinaus geht es immer. Westlich am Saal liegt der Waschraum für alle
  (`community_washroom`, Notiz 0067) mit Wasserhahn und Dusche, öffentlich und
  ohne Öffnungszeit.
- **Heizung** (Raumklima 2.7, Notiz 0023): Jede Wohnung, die Bäckerei, der
  Kiosk und das Gemeindezentrum haben einen Heizkörper (`{einheit}_radiator`,
  Bäckerei, Kiosk und Gemeindezentrum `bakery_radiator`, `kiosk_radiator`,
  `community_radiator`) im ersten Raum der Einheit; er heizt alle Räume der
  Einheit. Treppenhäuser, Keller und Maklerbüro sind unbeheizt. Haus C dämmt
  schlechter (`heat_loss_per_hour: Some(0.08)`, Standard 0,055 aus
  `balance.ron`).
- **Warteschlangen** (2.2, Notiz 0024): Laden der Bäckerei und Kiosk haben
  je eine Schlange (`bakery_queue_1`, `kiosk_queue_1`, die Kneipe `pub_queue_1`, Objekttyp `queue` mit
  sechs Warteplätzen) für die Übergabe an der Theke. Im Kiosk bedient die
  Schlange beide Theken.
- **Außenwelt:** `outside_work` mit zwölf abstrakten Arbeitsplätzen für die
  elf Pendler und `wholesale` (Großhandel, ab M2). Beide sind nur per Tram von
  `tram_stop` aus erreichbar.

### Belegung

13 Haushalte mit zusammen 30 Personen: 2 Bäcker, 2 Verkäufer, ein Wirt, eine Bedienung,
11 Pendler, ein Handwerker, 7 Rentner, 4 Arbeitslose, ein Flaschensammler. Jede Wohnung trägt ihre Belegung
(`occupancy: Some(Household(members: [...]))`, `Player` oder `Vacant`).
`SimWorld::populate_district` erzeugt daraus Möbel, Haushalte und Bewohner mit
Namen aus `content/names.ron` (Notiz 0011).

### Prüfungen

Der Content-Validator (`cargo run -p city_headless -- --validate`, Notiz 0020)
prüft jedes Viertel auf die Regeln des Projektplans: Erreichbarkeit, Portale,
genau ein Zugang je Wohnung, Pflichtobjekte (Tags in `objects.ron`, Liste in
`content/validation.ron`), Personalräume, Pflichtaufgaben der Betriebe und
Kapazität je Fläche. Er läuft in CI.

Darüber hinaus `crates/city_content/tests/mini_district.rs`:

- Von jedem Raum jeder Wohnung sind Bäckerei, Kiosk, Gemeindezentrum, Tafel,
  Notunterkunft und Tram erreichbar, hin und zurück, in unter 34 Spielminuten.
  Der längste Weg dauert etwa 13 Minuten (Bad `a_flat_5` ↔ Haltestelle).
- Kein Weg führt durch einen Ort mit Öffnungszeiten.
- Jede Außenzone ist höchstens 22 m lang, und kein Weg zwischen zwei Orten,
  die selbst keine Straßen- oder Hofabschnitte sind, läuft längs über zwei
  Straßen- oder zwei Hofabschnitte: Die Straße wird gequert, längs geht es
  über die Gehwege (Issue #115).
- Der Snapshot `mini_edge_costs` hält die Kosten aller Kanten fest.
- Türen liegen auf der gemeinsamen Kante beider Räume, kein Portal steht doppelt.
- Betten reichen für alle Bewohner.
- Personalräume sind nur für das Personal zugänglich.
- Jeder Betrieb hat einen Pflicht-Slot je Beschäftigtem. Beginnt eine Schicht
  vor Ladenöffnung oder an einem Ruhetag, zählen nur Slots in Räumen ohne
  Öffnungszeiten.

`crates/city_sim/src/population/tests.rs` prüft die Bewohner-Generierung
(Snapshot, Haushaltsgrößen, Arbeitsorte, stabile IDs) und dass Bäcker,
Verkäufer und Pendler am ersten Tag zur Arbeit gehen.

### Pflege

`mini.ron` wurde einmal mit einem Skript erzeugt und wird seitdem von Hand
gepflegt (das Skript liegt nicht im Repository). Neue Räume brauchen ein freies Rechteck,
mindestens ein Portal mit Position auf der gemeinsamen Kante und eindeutige IDs
für Räume und Objekte. Keine ID darf mit einem anderen Viertel kollidieren:
Orte werden über ihren Schlüssel gefunden.
