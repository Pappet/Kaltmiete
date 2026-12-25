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
müssen alle Hashes bleiben. Wer wann in LOD 0 ist, regelt Notiz 0040; hier hebt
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
| Treppe | `find_path` über den Antritt bis „Lauf 2 oben“, dann festes Stück über die Lochkante zum Austritt (Notiz 0036); abwärts umgekehrt. Steht der Körper schon mehr als 100 mm über dem Antritt und will hinauf, entfällt der Weg zum Antritt |
| Ende am Slot | erster erreichbarer Zugangspunkt in `access_mm`-Reihenfolge, dann gerade zum Slot-Punkt |
| Ende ohne Slot (auch wenn die Geometrie den Slot nicht kennt) | Standpunkt, auf das Netz gezogen |
| Tram, Ort ohne Kachel | kein Weg; der Körper steht bei der Ankunft am Standpunkt bzw. in keiner Kachel |

- **Start:** am Körper. Vom Slot geht es gerade zum ersten Zugangspunkt, von
  dem aus der nächste Wegpunkt erreichbar ist, von einem anderen nicht
  begehbaren Punkt gerade zum nächsten begehbaren.
- **Körper hinter dem Ort der Simulation** (Klemme, verweigerter Eintritt,
  Abbruch): Er geht durch alle Orte dazwischen, auf der kürzesten Folge zu Fuß
  (Breitensuche über die Portale). Liegt das Ziel schon auf diesem Weg, endet
  er dort. Nur wenn zu Fuß kein Weg existiert (etwa nur per Tram), setzt ihn
  ein gezählter **Abgleich** um.
- **Kein Weg im Netz:** gerade Ersatzstrecke, gezählt. **Seit Notiz 0042**
  versucht der Körper vorher einen Punkt höchstens 1 m neben dem Ziel.
- **Innenweg:** Wechselt ein Agent den Slot im selben Raum, geht der Körper
  mit Nenntempo (16 Ticks je Meter, bei 1× 1,875 m/s) hinüber, auch wenn er dort erst
  auf einen Mitakteur wartet. Die Interaktion läuft in der Simulation ab
  sofort.
- **Schlange:** Die letzte Kante endet am nächsten freien Warteplatz `w1`–`w6`.
  Rückt die Schlange vor, folgt der Körper als Innenweg.
- **Ende eines Tasks:** Mitten auf einer Kante bleibt der Körper stehen. Im
  Raum macht er den Slot frei: Hat sein Agent keinen neuen Task und keine
  Interaktion und wacht er nicht schon im nächsten Tick auf, geht der Körper
  mit Nenntempo zum Standpunkt des Agenten im selben Raum. Ein neuer Task
  bricht das ab, der nächste Weg beginnt unterwegs. Das ist vorläufig, siehe
  unten. **Seit Notiz 0042:** Er geht zu einem freien Ruhepunkt, seinem
  Standpunkt oder einem Punkt daneben, und weicht dort aus.
- `NavStats` zählt Kanten, Innenwege, Wege Untätiger zum Standpunkt (`idle`),
  Heimwege nach einem Abbruch auf der Kante (`sent_home`, Notiz 0042),
  Klemmen, Verzug, Ersatzstrecken, Abgleiche und Wege, deren Task vor der
  Ankunft des Körpers endete (`cut_short`). Es ist Statistik und geht nicht in
  den Hash ein.

### Tempo-Klemme

Wegkosten kennen weder Möbel noch die Lage der Slots. Für jede Kante gilt
deshalb höchstens 120 mm je Tick (3,6 m/s bei 1×) und mindestens 32 mm je Tick
(0,96 m/s). Ist der Weg zu lang, kommt der Körper nach `leg_arrival` an; ist er
zu kurz, kommt er früher an und wartet. Die Simulation merkt davon nichts.
**Abweichung von #119** (dort `arrive = leg_arrival`). Innenwege haben keine
Klemme.

### Festlegungen Q1 bis Q10

**Festgelegt (Peter, 2026-12-22):** Alle zehn gelten wie umgesetzt.

- **Q1:** P1 bis P3 aus Notiz 0036 sind bestätigt.
- **Q2 Tempo:** Die Schwellen 0,75–3,0 m/s prüft der Test ungeklemmt an allen
  Kanten von Standpunkt zu Standpunkt. Im Lauf gilt zusätzlich die Klemme.
  **Seit Notiz 0038** gilt 1:15 statt 1:12. Der Test prüft dieselben Wege je Tick
  (31,25 bis 125 mm), im Spiel sind das jetzt 0,94 bis 3,75 m/s.
- **Q3 Slot-Wechsel im Raum:** Innenweg mit Nenntempo. Ist die Interaktion
  vorher zu Ende, beginnt der nächste Weg unterwegs.
- **Q4 Restabstand:** Die Kapsel (0,28 m) darf Wände und Möbel berühren.
- **Q5 Haltung:** nur in der Ansicht. Liegen waagerecht auf Betthöhe, Sitzen um
  die Sitzhöhe niedriger.
- **Q6 Treppe:** Der Körper verteilt die Zeit gleichmäßig über die ganze
  Treppenkante. **Abweichung vom Projektplan** (60 % der Gehgeschwindigkeit) nur
  in der Darstellung: Die Kantenzeit rechnet weiter mit 60 %.
- **Q7 Abbruch:** Der Körper bleibt stehen, der nächste Weg beginnt dort. So
  gilt es mitten auf der Kante; im Raum weicht die vorläufige Regel für
  Untätige davon ab (nächster Abschnitt). **Geändert (Peter, 2026-12-22):** Wer
  danach nichts zu tun hat, geht nach höchstens 48 Ticks zu seinem Platz (Notiz 0042).
- **Q8 Gate:** Serie „Bäcker-Morgen“ in LOD 0 und Tempo-Tabelle; keine Sprünge,
  keine Kapsel tief in Wand oder Möbel.
- **Q9 Schlange:** Wartende stehen an ihrem Warteplatz, nicht am Standpunkt.
- **Q10 Slot-Endstück:** Die gerade Strecke Zugangspunkt → Slot-Punkt darf durch
  das Möbel gehen. Sie ist die Ausnahme von „jeder Punkt ist begehbar“ (#119)
  und wird eigens geprüft.

### Vorläufig umgesetzt, Frage an Peter

Diese drei Lesarten sind nicht festgelegt:

- **Untätige gehen zum Standpunkt.** Sonst stünde der Körper weiter am Slot,
  den die Simulation schon dem Nächsten gibt, und beide stünden ineinander.
  Alternativen: stehen bleiben, bis jemand den Slot belegt, oder immer stehen
  bleiben. Orte und Zeiten der Simulation ändern sich in keinem Fall.
  Wen ein Abbruch auf der Kante stehen ließ, der geht seit Notiz 0042 auch
  dorthin; das ist festgelegt (Q7).
- **Durchscheinende Quader.** Liegt ein Slot zum Stehen oder Knien auf der
  eigenen Grundfläche des Objekts und unter seiner Oberkante, zeichnet
  `city_view` den Quader durchscheinend und samt Leiste ohne Schatten; sonst
  steckte die Figur unsichtbar darin. Die Regel liest nur die Möbeldaten. In
  `mini` trifft sie Duschen und Haltestellendächer; seit Notiz 0055 nur noch
  dort, wo statt des Modells ein Quader steht. Sie gilt auch ohne LOD 0,
  die Serie `m3.txt` sieht dort also anders aus als bei ihrer Abnahme.
- **Blick am Standpunkt.** Wer an keinem Slot steht und nicht geht, blickt wie
  in LOD 2 vom Standpunkt zur Mitte des Orts. Das rechnet nur die Ansicht;
  `Body.yaw_cdeg` behält den Blick des letzten Slots. Dieselbe Regel gilt nach
  einem Abbruch auf der Kante, bis der Körper heimgeht, dann mit dem Blick, den
  LOD 2 dort zeigt.

### Ansicht und Werkzeuge

- **Slots auch in LOD 2:** Lage, Blick und Haltung am Slot zeigt die Ansicht seit
  dem Nachtrag in Notiz 0034 auch ohne Körper. Q5 und Q9 gelten damit in beiden
  Stufen.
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
Boden, Dauer und Ankunft. Der Slot des Körpers (oder der, zu dem er geht) muss
der sein, den die Simulation dem Agenten für Interaktion, Warten oder Schlange
gibt. Ein Innenweg ohne Slot ist nur erlaubt, wenn der
Agent untätig ist und der Weg an einem Ruhepunkt endet (Notiz 0042); untätig am
Slot steht ein Körper höchstens 2 Ticks, und nie stehen zwei am selben Slot. Orte
und Ankunftsticks vergleicht er mit einem LOD-2-Lauf daneben. Der Verzug darf in
diesen Läufen höchstens 24 Ticks betragen (doppelter Messwert, keine Grenze der
Simulation; mit künstlichen Abbrüchen wurden bis 234 gemessen). Läufe über drei
Tage mit allen Bewohnern laufen nur im Release, mit eigenem CI-Schritt.

### Messwerte

`mini`, Seed 1, nach #140 und #141, ohne Klemme. Alle m/s hier und in den Folgen sind
bei 1:12 gemessen (24 Ticks je Echtsekunde); seit Notiz 0038 gilt 1:15, also das
1,25-Fache. Neu erzeugen:
`cargo test --release -p city_headless --test lod0 -- --include-ignored --nocapture --test-threads 1`;
die Tabelle aller Kanten schreibt der Test nach
`CARGO_TARGET_TMPDIR/lod0_tempo.csv`. `LOD0_SEED=42` stellt die Läufe über drei
Tage auf einen anderen Seed.

**Tempo (min / Median / max):**

| Art | Standpunkt → Standpunkt (160 Kanten × 30 Bewohner) | 3 Tage, alle in LOD 0 (2637 Kanten, mit Slots) |
| --- | --- | --- |
| Tür | 0,78 / 1,59 / 2,47 | 0,97 / 1,75 / 3,21 |
| Treppe | 1,64 / 2,07 / 2,44 | 1,70 / 2,04 / 2,40 |
| Gehweg | 0,92 / 1,52 / 2,27 | 0,97 / 1,55 / 2,27 |

**Alle 30 Bewohner drei Tage in LOD 0:**

| Größe | Wert |
| --- | --- |
| geklemmte Kanten | 18 (alle zu schnell, Slot an Start oder Ziel), Verzug höchstens 12 Ticks = 6 Spielsekunden |
| geklemmt mit Folgekante | 0 |
| Ersatzstrecken / Abgleiche | 0 / 0 |
| Innenwege zu einem Slot | 494, 0,43–8,38 m; 37 länger als ihre Interaktion (26 × `pantry.take`, 9 × `goods.take_snack`, 2 × `checkout.pay`) |
| Wege Untätiger zum Standpunkt | 227, 0,38–5,86 m, Median 3,00 m |
| zwei Körper am selben Slot | nie |
| größter Schritt je Tick / Höhe neben dem Boden | 121,3 mm / 71 mm |
| Orte, Ankunftsticks, maskierter Hash | gleich LOD 2 |

**Körper näher als 0,3 m** (Paare × Ticks in denselben drei Tagen): Am Slot
bleiben 251. 228-mal geht jemand auf seiner Kante an einem Besetzten vorbei
(180 davon hinter der Bäckerei-Theke, sonst Fernseher und Kiosk-Stehtisch),
14-mal auf dem Weg zum Nachbarslot, 9-mal als Untätiger auf dem Weg vom
Fernseher weg. Abseits der Slots überwiegen zwei Untätige an benachbarten
Standpunkten (49 483, wie in LOD 2) und Begegnungen auf der Kante (1752).

Seeds 42, 7 und 99: 23 / 29 / 23 Klemmen, gleicher größter Verzug, 0 Abgleiche.
Dort greift auch die Untergrenze, 2 / 1 / 1 Mal zwischen Toilette und Sofa
(2,9 m in 109 Ticks, 0,65 m/s): Der Körper ist 17–18 Ticks früher da.

**Bäcker am Dienstag** (Peter Schwarz, Haus A, 2. OG): 16 Kanten mit
1,07–2,77 m/s, keine geklemmt, dazu 2 Innenwege und 1 Weg zum Standpunkt.

| Zeit | Ankunft bzw. Tätigkeit |
| --- | --- |
| 03:49:31 | steht auf |
| 03:51:16 | Dusche |
| 04:07:02 | Herd, vom Kühlschrank 0,71 m |
| 04:30:49 | geht vom Wasserhahn zum Standpunkt (5,45 m in 88 Ticks) |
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
| Wegbau je Weg | 0,20–0,39 ms |
| 1 Tag, jeder Tick, in LOD 2 / alle in LOD 0 | 0,45–0,81 s / 1,8–3,1 s |
| längster Tick, alle in LOD 0 | 5–20 ms |

### Grenzen

- **Abgleich springt sichtbar.** Er kommt nur noch vor, wenn kein Fußweg vom
  Körper zum Ort führt. In den gemessenen Läufen kam das nicht vor.
- **Verzug nach Störungen:** Nach Abbrüchen und verweigerten Eintritten geht der
  Körper Umwege und hinkt der Simulation länger hinterher als die 12 Ticks im
  ungestörten Lauf.
- **Belegter Slot-Punkt:** Wartet ein Agent nach der Interaktion noch im selben
  Task, bleibt sein Körper am Slot stehen, auch wenn ihn die Simulation schon
  dem Nächsten gibt.
- **Zwei Untätige am selben Standpunkt:** Der Standpunkt ist ein Hash auf ein
  Raster. 339 von 32 625 Paaren aus Bewohnern und Ort haben denselben Punkt,
  und weil die `AgentId` nicht am Seed hängt, immer dieselben. Sind beide
  zugleich untätig, stehen sie ineinander, wie in LOD 2: in zehn Tagen je nach
  Seed 2 bis 22 631 Paar-Ticks (Seed 3, rund 3 Spielstunden). **Mit Notiz 0042
  behoben:** In LOD 0 weicht einer aus, ohne feste Belegung.
- **Abbruch auf dem festen Stück der Treppe:** Der Körper geht erst zurück zum
  Austritt oder aufs Netz, dann in seine Richtung. Im ungestörten Lauf waren das
  bis zu 0,36 m. Auf `mini` sind es gerechnet höchstens 1,02 m, denn das Stück ist
  1,15 m lang.
- **Vorbeigehen am Slot:** Körper weichen nicht aus und gehen durch Besetzte
  hindurch (Zahlen oben). Das bleibt im MVP so (Notiz 0042).
- **Figur im Möbel:** Sitz- und Greif-Slots liegen teils knapp im Quader (Sofa
  10 cm, Backofen 13 cm, Toilette und Kiosk-Theke 8 cm, Tische 4 cm). Die Figur
  bleibt sichtbar.
- **Tram:** An den Slots der Haltestelle wartet niemand, weil die Fahrt am
  Standpunkt beginnt. Fahrgäste verschwinden mit der Ankunft dort.
- **Abbruch auf einem festen Stück:** Der Rückweg aufs Netz ist gerade und kann
  durch das Möbel gehen.
- **Treppenstück oben:** Die Höhe ist zwischen den drei Punkten linear. Gegen
  die einzelnen Stufen weicht sie rechnerisch um bis zu eine halbe Steigung
  (rund 83 mm) ab.
- **Knappe Untergrenze:** Die langsamste Kante von Standpunkt zu Standpunkt
  (`b_flat_3_living → b_flat_3_bedroom`) hat 0,777 m/s, die Schwelle ist 0,75.
  Der Test rechnet nur die 30 Bewohner von `mini`; andere Seeds liefern
  dieselben, weil die `AgentId` und damit der Standpunkt nicht am Seed hängen.
  Eine Sonde mit 400 erdachten Bewohnern (64 000 Wege) kam auf 0,686–2,550 m/s; 14
  Wege von 11 Bewohnern lagen unter 0,75, 10 davon zwischen Kiosk und Lager. Im
  Lauf fängt die Klemme das ab, bei neuen Bewohnern kann der Test reißen.
- Restabstand der Wege: Notiz 0036.

## Alternativen

- **Der Körper bestimmt die Ankunft:** Der Ablauf hinge von der Stufe ab, die
  Gleichheit mit LOD 2 wäre verloren.
- **Wegkosten neu kalibrieren statt klemmen:** Sie sind seit 0039 festgelegt,
  und Slots und Möbel kennt der Ortsgraph auch danach nicht.
- **Kanten nur bis zum Standpunkt, der Rest als Innenweg:** In der Sonde vor der
  Umsetzung (noch vor der Möbelrunde) dauerten so 149 statt 36 Innenwege länger
  als ihre Interaktion.
- **Bau-Radius 0,40 m gegen den Kontakt:** halbiert die begehbare Türbreite auf
  zwei Zellen.
- **60 % nur auf dem Treppenlauf:** Der ebene Teil käme auf bis zu 3,04 m/s
  (dieselbe Sonde).
- **Festes Stück im `Body` merken** (für Abbrüche darauf): mehr Zustand im Hash
  für einen seltenen Fall; die Regel „zum nächsten begehbaren Punkt“ genügt.

## Folgen

- `NavPoint` und `NavPortal` liegen jetzt in `city_nav::geometry`.
  `SlotPlacement` trägt zusätzlich die Haltung (`pose`), sonst fehlte sie in
  der Geometrie.
- Lange Läufe mit LOD 0 kosten jeden Tick; der Ereignissprung wirkt erst
  wieder, wenn kein Körper mehr da ist.
- **Mit 3.5 erledigt (Notiz 0040):** Stufen über Intents statt über den Haken,
  Aufstufen mitten auf der Kante und Abstufen. Die Notiz ergänzt auch die
  Aussagen oben zu Ereignissprung, `--nav grid` und Test-Haken. **Offen
  bleibt** ein Zwischenspeicher im Backend, weil `find_path` die Kachel je Aufruf
  dekodiert; nach den Messwerten dort eilt er nicht.
- **Mit 3.6 erledigt (Notiz 0042):** Festhänger zählen, unerreichbare Ziele
  versetzen, Untätige weichen einander aus. Gehende gehen weiter durcheinander
  hindurch.
- **Offen, Frage an Peter:** die drei vorläufigen Lesarten oben und die Abnahme
  der Bilder.

## Nachtrag: Abgewiesene kehren vor der Tür um (Issue #158)

Die Simulation prüft den Zutritt erst am Ende der Kante. Der Körper war dann
schon durch die Tür und drehte drinnen um.

**Ankunft und Ablauf bleiben gleich LOD 2.** Die Simulation ändert sich nicht.
Nur der Körper fragt früher: Auf den letzten 0,6 m vor einer Tür macht er in jedem
Tick dieselbe Prüfung wie die Ankunft, mit deren Uhrzeit (`leg_arrival`). So
entscheidet er auch dann wie die Simulation, wenn der Laden dazwischen öffnet oder
schließt.

- **Abgewiesen:** Der Weg endet vor der Tür. Der Körper steht dort, bis die
  Simulation die Kante abbricht oder umleitet, und geht dann von dort los.
- **Doch noch offen:** Er geht weiter, auch wenn die Tür erst im Tick der Ankunft
  aufgeht (`enter_after_all`). Dafür gilt die Tempo-Klemme, er kommt also später an:
  höchstens 233 Ticks (knapp 8 s bei 1×) nach der Simulation, gemessen in 74 Fällen.
- **Tür geht hinter ihm zu:** Er ist schon drin und kehrt wie bisher dort um
  (`eintritt_verweigert`). Das lässt sich ohne Vorwissen nicht vermeiden.
- **Gilt für Türen und Durchgänge.** Auf Treppen, Gehwegen und in LOD 2 bleibt es,
  wie es war.
- **Zustand:** nichts Neues im `Body`. Der Hash ändert sich nur in Läufen mit
  LOD 0, in denen jemand abgewiesen wird. `NavStats::turned_away` zählt mit.

**Ansicht:** Das Blatt bleibt für Abgewiesene zu, auch während sie sich abwenden,
bis sie das Feld vor der Tür verlassen. Für alle anderen öffnet es wie bisher. Wer
davor wartet, blickt auf die Tür.

**Vorläufig, Frage an Peter:**

- **Abstand:** Er hält 0,48 bis 0,6 m vor der Mitte der Tür. Empfehlung: so lassen.
- **Wartezeit:** Er steht so lange davor, wie der Weg von der Tür zum Ziel gedauert
  hätte: gemessen 1,0 / 1,7 / 6,1 s bei 1:12 (min / Median / max, Test
  `abgewiesen_bleibt_draussen`), bei 1:15 ein Fünftel weniger. Kürzer ginge nur,
  wenn die Simulation früher abbräche; dann änderten sich alle Hashes. Empfehlung:
  so lassen.

**Verworfen:** den Zutritt in der Simulation an der Tür prüfen (ändert Ankünfte und
Haupt-Hashes); beim Aufbruch entscheiden (die Sperre kommt meist erst unterwegs).

**Häufigkeit:** In drei ungestörten Tagen mit allen Bewohnern in LOD 0 (Seed 1) wird
niemand abgewiesen, denn schon die Aktionswahl prüft die Uhrzeit der Ankunft. Es
passiert nur, wenn unterwegs etwas zugeht.

**Grenzen:** Geht dieselbe Tür für einen anderen auf, steht der Abgewiesene vor der
offenen Tür, und ein Drehblatt kann durch ihn schwingen. Geht sie auf seinen letzten
0,6 m zu, hält er auf der Stelle, auch in der Zarge. Wer erst hinter der Tür
in LOD 0 aufsteigt, beginnt dort, wo LOD 2 ihn zeigte, also drinnen.
