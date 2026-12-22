# 0037 – Bewegung in LOD 0

- **Status:** vorgeschlagen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.4, Issue #119)
- **Bezug:** 0004 (`NavBackend`), 0034 (Brücke und LOD 2), 0035 (Slots),
  0036 (Raster-Navigation), 0039 (Wegkosten); Issue #128; Projektplan,
  Kapitel „Treppen“ und „Übergänge“

## Kontext

In LOD 2 kennt die Simulation nur den Ort eines Agenten und den Tick der
nächsten Ankunft; die Ansicht legt dazwischen eine gerade Linie (Notiz 0034).
In LOD 0 soll er durch Türen, um Möbel und über die Treppe gehen und am Slot
stehen. Raster und Übergabepunkte gibt es seit 0036, die Zeit je Kante seit
0039.

Der Ablauf darf dabei nicht von der Stufe abhängen, und ohne Agenten in LOD 0
müssen alle Hashes bleiben. Wer wann in LOD 0 ist, regelt erst 3.5; hier hebt
nur ein Test-Haken Agenten.

## Entscheidung

### Zeitmodell: Der Körper folgt der Simulation

**Abweichung vom Projektplan** (dort dauert eine Route in LOD 0 anders als eine
interpolierte; #128 verlangt, das hier festzuhalten): Die Bewegung bestimmt
nicht, wann jemand ankommt. Die Simulation rechnet jede Kante wie in LOD 2
(`leg_arrival` aus den Wegkosten); der Körper geht seinen echten Weg in dieser
Zeit. Entscheidungen, Reservierungen und Ankünfte sind damit in beiden Stufen
gleich.

### Körper und Weg (`city_sim::body`)

- **`Body`** haben nur Agenten mit `LodLevel::Full`: `pos_mm`, `yaw_cdeg`,
  `tile` (Kachel, in der er steht), `at_slot` und `leg`.
- **`LegPath`** ist ein Streckenzug in mm mit `depart`, `arrive`, Länge bis zu
  jedem Punkt, Kachel je Segment (`None` = festes Stück) und Ende (`end_tile`,
  `end_slot`). Die Lage je Tick folgt aus
  `s = total × (now − depart) / (arrive − depart)`, ganzzahlig.
- **Lage aus dem Weg** setzt nur `settle_body(now)`. Es läuft in jedem Tick
  (`advance_bodies`, letztes System der Ausführung) und vor jeder Änderung am
  Weg; ein neuer Weg beginnt dadurch am Körper. Ohne Weg setzt nur
  `Body::relocate` um (Tram, Parken, Abgleich).
- **`at_slot`** entsteht am Ende eines Wegs mit `end_slot` und überdauert das
  Ende des Tasks. Slot-Punkte sind oft nicht begehbar, und die nächste Abfahrt
  muss das wissen.
- **Über #119 hinaus** gehen `tile`, `at_slot`, die Kachel je Segment und das
  Ende des Wegs, dazu die Zähler in `NavStats`.
- **Blick:** `yaw_cdeg` ändert sich nur am Slot. Die Laufrichtung rechnet die
  Ansicht, im Zustand steht kein Winkel aus Trigonometrie.

### Navigation in der Simulation (`city_sim::nav`)

- `SimWorld::set_nav(Arc<dyn NavBackend>, NavGeometry)` baut die Netze aller
  Kacheln. Koordinaten müssen unter 8192 m bleiben. Ein Wechsel ist nicht
  möglich, solange Körper da sind, denn deren Slot-Indizes zeigen in die alte
  Geometrie.
- `NavGeometry` (`city_nav::geometry`) enthält nur Daten: Kacheln, Orte,
  Portale, Portal je Ortspaar und Slots. `city_graybox::nav_geometry` erzeugt
  sie beim Aufrufer, `city_sim` hängt nicht von `city_graybox` ab. Das Portal
  je Paar ist dieselbe Wahl wie in LOD 2 und in den Wegkosten.

### Wegbau

| Stück | Herkunft |
| --- | --- |
| Tür, Durchgang, Gehweg | `find_path` bis zum Portalpunkt und dahinter in der nächsten Kachel weiter |
| Treppe | `find_path` über den Antritt bis „Lauf 2 oben“, dann festes Stück über die Lochkante zum Austritt (Notiz 0036); abwärts umgekehrt |
| Ende am Slot | erster erreichbarer Zugangspunkt in `access_mm`-Reihenfolge, dann gerade zum Slot-Punkt |
| Ende ohne Slot (auch wenn die Geometrie den Slot nicht kennt) | Standpunkt, auf das Netz gezogen |
| Tram, Ort ohne Kachel | kein Weg; der Körper steht bei der Ankunft am Standpunkt bzw. in keiner Kachel |

- **Start:** am Körper. Vom Slot geht es gerade zum ersten Zugangspunkt, von
  dem aus der nächste Wegpunkt erreichbar ist, von einem anderen nicht
  begehbaren Punkt gerade zum nächsten begehbaren.
- **Körper hinter dem Ort der Simulation** (Klemme, verweigerter Eintritt,
  Abbruch): Er geht durch das Portal zurück, das seine Kachel mit dem Ort
  verbindet. Gibt es keines, setzt ihn ein gezählter **Abgleich** um.
- **Kein Weg im Netz:** gerade Ersatzstrecke, gezählt.
- **Innenweg:** Wechselt ein Agent den Slot im selben Raum, geht der Körper
  mit Nenntempo (16 Ticks je Meter = 1,5 m/s) hinüber, auch wenn er dort erst
  auf einen Mitakteur wartet. Die Interaktion läuft in der Simulation ab
  sofort.
- **Schlange:** Die letzte Kante endet am nächsten freien Warteplatz `w1`–`w6`.
  Rückt die Schlange vor, folgt der Körper als Innenweg.
- **Ende eines Tasks:** Der Körper bleibt stehen, wo er gerade ist.
- `NavStats` zählt Wege, Klemmen, Verzug, Ersatzstrecken, Abgleiche und
  abgebrochene Wege. Es ist Statistik und geht nicht in den Hash ein.

### Tempo-Klemme

Wegkosten kennen weder Möbel noch die Lage der Slots. Für jede Kante gilt
deshalb höchstens 120 mm je Tick (2,88 m/s bei 1×) und mindestens 32 mm je Tick
(0,77 m/s). Ist der Weg zu lang, kommt der Körper nach `leg_arrival` an; ist er
zu kurz, kommt er früher an und wartet. Die Simulation merkt davon nichts.
**Abweichung von #119** (dort `arrive = leg_arrival`). Innenwege haben keine
Klemme.

### Festlegungen Q1 bis Q10

**Festgelegt (Peter, 2026-12-22):** Alle zehn gelten wie umgesetzt.

- **Q1:** P1 bis P3 aus Notiz 0036 sind bestätigt.
- **Q2 Tempo:** Die Schwellen 0,75–3,0 m/s prüft der Test ungeklemmt an allen
  Kanten von Standpunkt zu Standpunkt. Im Lauf gilt zusätzlich die Klemme.
- **Q3 Slot-Wechsel im Raum:** Innenweg mit Nenntempo. Ist die Interaktion
  vorher zu Ende, beginnt der nächste Weg unterwegs.
- **Q4 Restabstand:** Die Kapsel (0,28 m) darf Wände und Möbel berühren.
- **Q5 Haltung:** nur in der Ansicht. Liegen waagerecht auf Betthöhe, Sitzen um
  die Sitzhöhe niedriger.
- **Q6 Treppe:** Der Körper verteilt die Zeit gleichmäßig über die ganze
  Treppenkante. **Abweichung vom Projektplan** (60 % der Gehgeschwindigkeit) nur
  in der Darstellung: Die Kantenzeit rechnet weiter mit 60 %.
- **Q7 Abbruch:** Der Körper bleibt stehen, der nächste Weg beginnt dort.
- **Q8 Gate:** Serie „Bäcker-Morgen“ in LOD 0 und Tempo-Tabelle; keine Sprünge,
  keine Kapsel tief in Wand oder Möbel.
- **Q9 Schlange:** Wartende stehen an ihrem Warteplatz, nicht am Standpunkt.
- **Q10 Slot-Endstück:** Die gerade Strecke Zugangspunkt → Slot-Punkt darf durch
  das Möbel gehen. Sie ist die Ausnahme von „jeder Punkt ist begehbar“ (#119)
  und wird eigens geprüft.

### Ansicht und Werkzeuge

- **`city_scene`:** Bei Agenten in LOD 0 wertet `scene()` den Weg zur
  gebrochenen Zeit des Frames aus; Stockwerk und Gebäude kommen aus
  `Body.tile` statt aus `Location`. Tätigkeit und Unsichtbarkeit (Tram,
  Außenwelt) folgen weiter der Simulation.
- **`city_view`:** setzt die Navigation immer. Die Zeile `lod0 NAME` einer
  Aufnahmeserie hebt einen Bewohner, nur mit dem Feature `lod0-hook`
  (`shots/m3-lod0.txt`).
- **`city_headless --nav grid`:** setzt die Raster-Navigation, hebt aber
  niemanden. Mehrere Viertel ergeben Exit-Code 2, weil eine `NavGeometry` für
  genau eines gilt.
- **Test-Haken** (Feature `test-hooks`): `set_full_for_test` stellt den Körper
  an den Slot des Agenten, sonst an den Standpunkt, und verweigert ohne
  Navigation, ohne Kachel und unterwegs. Dazu `leg_path_for_test`,
  `state_hash_masked` und `set_place_locked`. `body()` und `nav_stats()` sind
  immer öffentlich.

### Determinismus

- **Ohne LOD 0 bleibt jeder Hash gleich,** auch mit `--nav grid`
  (`--check-determinism --days 3`: `bdefdfdb5bdf255d`, `bdbac63275599894`,
  `ead552cdc82e718e`). Ohne `Body` schreibt der Hash nichts, auch keine Marke.
- **Mit LOD 0** kommen `LodLevel::Full` und `Body` in den Hash.
  `state_hash_masked` lässt beides weg und muss gleich dem Lauf in LOD 2 sein.
  Feste Hash-Werte für LOD 0 hält kein Test; geprüft wird immer gegen einen
  zweiten Lauf.
- **Ereignissprung:** Solange ein Körper existiert, liefert `next_event_tick`
  den Tick `now`, und `run_until` rechnet jeden Tick. `wake_agents` weckt
  unabhängig von der Stufe.
- **Standpunkt im Hash:** Der SplitMix-Versatz je Agent und Ort steckt über
  `pos_mm` schon ab 3.4 im Hash, nicht erst ab 3.5 (0034). Er ist
  zustandslos und deshalb die Ausnahme von „Zufall nur über `agent_rng`“. Die
  ganzzahlige Fassung `standpoint_mm` liegt in `city_nav::geometry`, nicht wie
  in 0034 angekündigt in `city_core`; LOD 2 nutzt weiter `standpoint` (auf
  `mini` höchstens 1 mm Unterschied).
- **Gleitkomma:** Der Körper hängt nur an drei Stellen davon ab:
  1. Transport zum `NavBackend` (mm → `f32`-Meter → mm, auch die Dreiecke der
     Kacheln), unter 8192 m verlustfrei.
  2. `WALK_TICKS_PER_METER as u64` für Innenwege, exakt 16.
  3. Portalwahl beim Aufrufer (`cheapest_portal`), dieselbe Rechnung wie für
     die Wegkosten.

  Verboten sind dort `mul_add`, `hypot` und Winkelfunktionen.

### Prüfung

`crates/city_headless/tests/lod0.rs` geht in jedem Tick mit jedem Körper mit:
begehbar oder erlaubtes festes Stück, Schritt ≤ 125 mm, Höhe ≤ 80 mm neben dem
Boden, Dauer, Ankunft und Slot. Orte und Ankunftsticks vergleicht er mit einem
LOD-2-Lauf daneben. Der Verzug darf in diesen Läufen höchstens 24 Ticks
betragen (doppelter Messwert, keine Grenze der Simulation). Läufe über drei
Tage mit allen Bewohnern laufen nur im Release, mit eigenem CI-Schritt.

### Messwerte

`mini`, Seed 1, nach #140 und #141, m/s bei 1×, ohne Klemme. Neu erzeugen:
`cargo test --release -p city_headless --test lod0 -- --nocapture --test-threads 1`;
die Tabelle aller Kanten schreibt der Test nach
`CARGO_TARGET_TMPDIR/lod0_tempo.csv`.

**Tempo (min / Median / max):**

| Art | Standpunkt → Standpunkt (160 Kanten × 30 Bewohner) | 3 Tage, alle in LOD 0 (2637 Kanten, mit Slots) |
| --- | --- | --- |
| Tür | 0,78 / 1,59 / 2,47 | 0,92 / 1,75 / 3,21 |
| Treppe | 1,64 / 2,07 / 2,44 | 1,70 / 2,04 / 2,40 |
| Gehweg | 0,92 / 1,52 / 2,27 | 0,97 / 1,55 / 2,27 |

**Alle 30 Bewohner drei Tage in LOD 0:**

| Größe | Wert |
| --- | --- |
| geklemmte Kanten | 20 (alle zu schnell, Slot an Start oder Ziel), Verzug höchstens 12 Ticks = 6 Spielsekunden |
| geklemmt mit Folgekante | 0 |
| Ersatzstrecken / Abgleiche | 0 / 0 |
| Innenwege | 491, 0,71–8,38 m; 27 länger als ihre Interaktion (25 × `pantry.take`) |
| größter Schritt je Tick / Höhe neben dem Boden | 121,3 mm / 71 mm |
| Orte, Ankunftsticks, maskierter Hash | gleich LOD 2 |

Seeds 42, 7 und 99: 28 / 36 / 28 Klemmen, gleicher größter Verzug, 0 Abgleiche.
Dort greift auch die Untergrenze, 2 / 1 / 2 Mal zwischen Toilette und Sofa
(2,9 m in 109 Ticks, 0,65 m/s): Der Körper ist 17–18 Ticks früher da.

**Bäcker am Dienstag** (Peter Schwarz, Haus A, 2. OG): 16 Kanten mit
1,32–2,77 m/s, keine geklemmt, dazu 2 Innenwege.

| Zeit | Ankunft bzw. Tätigkeit |
| --- | --- |
| 03:49:31 | steht auf |
| 03:51:16 | Dusche |
| 04:07:02 | Herd, vom Kühlschrank 0,71 m |
| 04:50:21 | verlässt das Wohnzimmer |
| 04:57:14 | Ofen 1 |
| 05:18:17 | Theke 2 |
| 05:41:59 | Ofen 1, um 06:02:58 weiter zu Ofen 2 (4,06 m in 65 Ticks) |
| 06:38:25 | Theke 1 |

**Leistung** (Release, 4 Kerne, neben anderen Arbeiten; grobe Werte ohne
Schwelle, geringere bis hohe Last):

| Größe | Wert |
| --- | --- |
| `set_nav` (75 Kacheln) | 9,6–18 ms |
| Wegbau je Kante | 0,31–0,39 ms |
| 1 Tag, jeder Tick, in LOD 2 / alle in LOD 0 | 0,45–0,81 s / 2,4–3,1 s |
| längster Tick, alle in LOD 0 | 5–20 ms |

### Grenzen

- **Abgleich springt sichtbar.** Er kommt vor, wenn den Körper mehr als ein
  Portal vom Ort trennt, etwa wenn es nach einem verweigerten Eintritt in die
  Gegenrichtung geht und der Körper zu Beginn der Folgekante noch nicht zurück
  ist. In den gemessenen Läufen kam das nicht vor.
- **Umweg auf der Treppe:** Wer nach einem Abbruch auf dem Lauf steht und
  hinauf will, geht erst zum Antritt hinunter.
- **Belegter Slot-Punkt:** Ein untätiger Körper bleibt am Slot, auch wenn ihn
  die Simulation schon dem Nächsten gibt. Beide stehen dann ineinander.
- **Abbruch auf einem festen Stück:** Der Rückweg aufs Netz ist gerade und kann
  durch das Möbel gehen.
- **Treppenstück oben:** Die Höhe ist zwischen den drei Punkten linear. Gegen
  die einzelnen Stufen weicht sie rechnerisch um bis zu eine halbe Steigung
  (rund 83 mm) ab.
- **Knappe Untergrenze:** Die langsamste Kante von Standpunkt zu Standpunkt
  (`b_flat_3_living → b_flat_3_bedroom`) hat 0,777 m/s, die Schwelle ist 0,75.
  Der Test läuft nur mit Seed 1; andere Bewohner oder Möbel können ihn reißen.
- Restabstand der Wege: Notiz 0036.

## Alternativen

- **Der Körper bestimmt die Ankunft:** Der Ablauf hinge von der Stufe ab, die
  Gleichheit mit LOD 2 wäre verloren.
- **Wegkosten neu kalibrieren statt klemmen:** Sie sind seit 0039 festgelegt,
  und Slots und Möbel kennt der Ortsgraph auch danach nicht.
- **Kanten nur bis zum Standpunkt, der Rest als Innenweg:** In der Sonde vor der
  Umsetzung dauerten so 149 statt 36 Innenwege länger als ihre Interaktion.
- **Bau-Radius 0,40 m gegen den Kontakt:** halbiert die begehbare Türbreite auf
  zwei Zellen.
- **60 % nur auf dem Treppenlauf:** Der ebene Teil käme auf bis zu 3,04 m/s.
- **Festes Stück im `Body` merken** (für Abbrüche darauf): mehr Zustand im Hash
  für einen seltenen Fall; die Regel „zum nächsten begehbaren Punkt“ genügt.

## Folgen

- `NavPoint` und `NavPortal` liegen jetzt in `city_nav::geometry`.
  `SlotPlacement` trägt zusätzlich die Haltung (`pose`), sonst fehlte sie in
  der Geometrie.
- Lange Läufe mit LOD 0 kosten jeden Tick; der Ereignissprung wirkt erst
  wieder, wenn kein Körper mehr da ist.
- **Offen für 3.5:** Stufen über Intents statt über den Haken; Aufstufen
  mitten auf der Kante (Projektplan, „Übergänge“) und Abstufen; ein
  Zwischenspeicher im Backend, weil `find_path` die Kachel je Aufruf dekodiert.
- **Offen für 3.6:** Ausweichen und Festhänger. Körper gehen durcheinander
  hindurch.
- **Offen:** Regel für untätige Körper am Slot (siehe Grenzen); Peters Abnahme
  der Bilder.
