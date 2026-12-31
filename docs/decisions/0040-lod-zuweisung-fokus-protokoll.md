# 0040 – LOD-Zuweisung, Fokus und Protokoll

- **Status:** vorgeschlagen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.5, Issue #120)
- **Bezug:** 0034 (Brücke und LOD 2), 0036 (Raster-Navigation), 0037
  (Bewegung in LOD 0), 0041 (First-Person-Controller); Umsetzungsplan,
  Abschnitt 2.1; Projektplan, „LOD-Fokus und Zeitfaktor“ und „Übergänge“

## Kontext

Seit 0037 kann ein Bewohner in LOD 0 echte Wege gehen, gehoben hat ihn aber nur
ein Test-Haken. Jetzt entscheidet die Simulation selbst, wer LOD 0 bekommt. Drei
Bedingungen gelten:

- Die Stufe ist Teil des deterministischen Verlaufs. Sie hängt nur von Intents
  ab, nie von der Kamera oder der Bildrate.
- Die Stufe ändert nie den Ablauf. Orte, Ankünfte und Entscheidungen bleiben die
  von LOD 2 (Notiz 0037).
- Ohne Fokus bleiben alle Hashes, wie sie sind.

Dazu verlangt das M3-Gate eine aufgezeichnete Kamerafahrt mit einem Wechsel des
Zeitfaktors, die sich nachrechnen lässt.

## Entscheidung

### Wer in LOD 0 kommt (`city_sim::nav::lod`)

`assign_lod` läuft in jedem Tick gleich nach den Intents. Die Stufe folgt nur aus
dem Zustand (`Location`, `CurrentTask`), den Intents und der bisherigen Stufe.
Den Körper liest sie nie: Er quert eine Tür zu einer anderen Zeit als die
Simulation, die Stufe würde flackern.

| Regel | Inhalt |
| --- | --- |
| Voraussetzung | Navigation gesetzt, Zeitfaktor 1× und mindestens ein Fokus. Schneller als 1× sind alle in LOD 2. |
| Fokuspunkte | Die letzte Pose des Spielers (Augen) und der letzte `SetFocus`. Beide gelten nebeneinander, bis sie ersetzt werden. |
| Im Haus | Wer im selben Gebäude ist wie ein Fokus, auf allen Stockwerken. |
| Draußen | Wer waagerecht höchstens 35 m von einem Fokus entfernt ist. Wer schon in LOD 0 ist, bleibt es bis 45 m. |
| Andere Häuser | bleiben in LOD 2, auch im Umkreis. |
| Unterwegs | Beide Orte der Kante zählen, denn man sieht den Bewohner auf beiden Seiten der Tür. Der Abstand gilt ab dem Punkt, den LOD 2 zeigt. |
| Nie | Außenwelt, Tram und Kopien des Viertels: Dort gibt es keine Kachel oder keinen Körperweg. |
| Budget | Die 80 Nächsten nach (Abstand, `AgentId`). `mini` hat 30 Bewohner, dort greift es nie; nur ein Unit-Test belegt es. |

- **Gedächtnis** der Spanne 35/45 m ist die Stufe selbst. Sie stand schon im
  Hash, es kommt kein neues Feld dazu.
- **Reihenfolge:** erst alle Abstufungen, dann alle Aufstufungen, je nach
  `AgentId`. Ein Ortswechsel wirkt im nächsten Tick.

### Ort eines Fokuspunkts (`city_nav::motion::place_at`)

Ein Punkt gehört zu dem Ort, in dessen Grundriss und Stockwerk er liegt, in
ganzen mm. Ein Stockwerk beginnt **100 mm unter seinem Boden** und endet, wo das
nächste beginnt. Die Zugabe ist nötig, weil Zellen des Netzes an Kanten bis zu
85 mm unter dem Boden liegen: Ein Punkt dort gehörte sonst zum Stockwerk darunter
oder zu keinem Ort. Zwischen den Stockwerken bleibt keine Lücke, das Auge ist
deshalb auf der ganzen Treppe im selben Haus.

Ohne Treffer gilt der Fokus als **draußen**. Das trifft das Gelände zwischen den
Häusern, aber auch die fünf Lücken der Gebäudehüllen, in denen kein Raum liegt
(Notiz 0033):

- Haus A, Erdgeschoss, x 15 bis 20 m, z −5 bis 0 m
- Haus B, Erdgeschoss, x 34 bis 42 m, z −12 bis 0 m
- Haus C, 1. Stock, x 56 bis 64 m, z −12 bis 0 m
- Bäckerei, Erdgeschoss, x 0 bis 8 m, z 20 bis 25 m
- Gemeindezentrum, Erdgeschoss, x 38 bis 42 m, z 20 bis 26 m

Das sind geschlossene Blöcke, zu Fuß kommt dort niemand hin. Treffen kann es nur
den Blick einer schwebenden Kamera. Trifft er auch auf keinem anderen Stockwerk
einen Raum, bleibt das Haus in LOD 2.

### Kein Ereignissprung mit Fokus

Kann es LOD 0 geben (Voraussetzung oben) oder existiert noch ein Körper, rechnet
`run_until` jeden Tick, auch wenn gerade niemand gehoben ist. Wer unterwegs ist,
kann den 35-m-Kreis ohne jedes Ereignis erreichen; ein Sprung ginge darüber
hinweg. Ab 5× stuft der Tick des Wechsels alle ab, danach springt die Simulation
wieder.

### Aufstufen und Abstufen

- **In Ruhe:** Der Körper steht am Slot der laufenden Interaktion, am Warteplatz
  oder am Platz des Wartens auf Mitakteure, sonst am Standpunkt.
- **Unterwegs:** Er beginnt an dem Punkt der Kante, den LOD 2 zeigt
  (`leg_point_mm`), auf das Netz gezogen (`project_leg_point`). Tür, Durchgang
  und Gehweg nehmen die Kachel der Portalseite, die Treppe die räumlich nähere.
  Von dort geht er in der restlichen Zeit weiter, mit der Tempo-Klemme aus 0037.
- **Im Tick der Ankunft** beginnt trotzdem noch ein Weg, sonst käme der Körper
  nicht zum Slot.
- **Abstufen** nimmt nur den Körper weg. Reise, Interaktion und Weckzeit bleiben.
  Die Umrechnungen aus dem Projektplan entfallen, weil die Zeiten immer von der
  Simulation kommen.
- **Test-Haken:** `set_full_for_test` hält einen Bewohner jetzt in LOD 0, auch
  ohne Fokus. Er zählt nicht ins Budget.

### Protokoll und `--replay`

- **Format** (`city_save::replay`, seit #143): eine Zeile je Eintrag. Der Kopf
  nennt Szenario, Prüfsumme des Contents, Navigation und Starttick, danach folgen
  Intents und Zustands-Hashes mit ihrem Tick. Positionen stehen in ganzen mm,
  Winkel in Hundertstelgrad, genau wie die Simulation sie bekommt
  (`Intent::quantized`).
- **`city_headless --replay DATEI`** baut die Welt nach dem Kopf, rechnet ab
  Tick 0 und vergleicht jeden Hash. Die letzte Zeile ist das Ende.

  | Exit-Code | Bedeutung |
  | --- | --- |
  | 0 | alle Hashes gleich |
  | 1 | erste Abweichung, mit Tick, Uhrzeit, Soll, Ist und letztem gleichen Tick |
  | 2 | falscher Aufruf, unlesbares Protokoll, anderer Content oder kein Hash |

- **Seit Notiz 0071** beginnt ein Protokoll auch an einem Spielstand, und eine abgeschnittene
  letzte Zeile ist kein Fehler mehr.
- **Prüfsumme:** über alle `*.ron` im Content-Ordner samt Pfaden und
  Kommentaren. Schon ein geänderter Kommentar macht ein Protokoll ungültig. Das
  ist gewollt streng.
- **Grenze:** Ein verfälschter Fokus fällt nur auf, wenn er beim nächsten Hash
  noch gilt oder bis dahin Spuren hinterlässt, etwa einen Körper an anderer
  Stelle. Ist er vorher ersetzt und der Rest gleich, bleiben alle Hashes gleich.
  Für Posen gilt dasselbe. Wer eine Fahrt prüfen will, setzt die Hashes dicht.

### Szenario, Bericht, Monitor

- **`ScenarioDef.intents`** nimmt `Focus(at, place)` und `TimeScale(at, scale)`.
  Der Fokus liegt in der Mitte des Orts auf Bodenhöhe. `at` ist Spieltag ab 1 und
  Uhrzeit (`"2 04:00"` oder `"2 04:00:30"`), Minuten und Sekunden zweistellig.
- **Zeiten nach dem Laufende** sind kein Fehler, damit kürzere Läufe möglich
  bleiben. `city_headless` nennt ihre Zahl und warnt bei einem Fokus ohne
  `--nav grid`.
- **Bericht:** Ticks mit LOD 0, Auf- und Abstufungen und Aufstufungen unterwegs
  je Tag, größter Abstand und Verzug seit dem Start. Im CSV nur an Tagen mit
  LOD 0.
- **`city_monitor`** zeigt die Stufe in Liste, Steckbrief und Summenzeile. Hat
  das Szenario Intents, setzt er die Navigation und reiht sie ein. Mit Kopien des
  Viertels lehnt er sie ab.

### Fokus aus der Ansicht (`city_view::focus`)

`city_view` setzt die Navigation beim Laden. In First-Person sendet der Takt je
Tick die Pose (Notiz 0041), die schon ein Fokuspunkt ist, und dazu den Fokus am
Auge. Ohne ihn bliebe nach dem Wechsel aus dem Beobachter dessen alter Punkt als
zweiter Fokus stehen.

Beim Beobachter gilt das Erste, das zutrifft:

1. der verfolgte Bewohner, an seinem Fußpunkt
2. die Kamera, wenn sie in einem gezeigten Stockwerk eines Hauses steht oder
   höchstens 2,5 m über dem Boden draußen
3. der erste Boden in einem Haus, den der Blick trifft, vom höchsten gezeigten
   Stockwerk abwärts
4. der Boden draußen, wo der Blick ihn trifft, sonst unter der Kamera

Der Boden draußen ist der des Erdgeschosses, beim Schnitt auf den Keller der des
Kellers. Ein Blick zählt bis 80 m, waagerecht gemessen.

- **Gesendet** wird vor jedem Wechsel auf 1×, auch unverändert. Bei 1× geht der
  Fokus nur hinaus, wenn er die Zelle (16 m im Grundriss) oder das Haus wechselt.
  Bei Pause, im Zeitraffer und in Aufnahmeserien ruht er. Endet ein Zeitraffer des
  Spielers von selbst (Notiz 0059), gehen Fokus und 1× am Tick des Halts hinaus.
- **Kein Bruch mit der Regel oben:** Der Fokus ist ein Intent und steht im
  Protokoll. Die Kamera bestimmt, welcher Intent kommt; die Stufe folgt nur aus
  dem Intent.
- **Kamera und Verfolgter** stammen beim Beobachter aus dem Frame davor, weil
  beide sich erst nach dem Takt bewegen.
- **Nach `Tab` in den Beobachter** bleibt die letzte Pose Fokus. Dann gelten zwei
  Punkte: der Spieler und der Blick.
- **Wertefeld (`F7`):** „LOD 0: n“ zählt die sichtbaren Bewohner, die gerade echte
  Wege gehen.
- **Grenze:** Es zählen nur Böden, keine Wände. Geht ein flacher Blick durch die
  Fassade und trifft im Haus keinen Boden, liegt der Fokus dahinter.
- **Szenario-Intents** wendet `city_view` nicht an und meldet das beim Start.

### Vorläufig umgesetzt, Fragen an Peter

1. **Wann wechselt ein Haus?** Vorläufig in dem Tick, in dem ein Fokus es
   betritt, und **ohne Spanne an der Hauswand**. Wer in der Tür hin und her geht,
   schaltet das ganze Haus jedes Mal um. Zu sehen ist davon wenig: Wer ruht,
   steht in LOD 2 schon dort, wo ihn das Aufstufen hinstellt (Nachtrag in Notiz
   0034); vorher sprang er vom Standpunkt an Bett, Herd oder Theke. Nur wer gerade
   geht, wechselt von der Linie auf seinen echten Weg, und die Ansicht lässt ihn
   in 0,25 s hinübergleiten, außer über eine Stockwerksgrenze: Auf der Treppe
   springt er dann, gemessen 1,4 bis 2,8 m. **Abweichung vom
   Projektplan** (dort schon ab dem Grundstück). Alternative: 3 m vor der Wand
   aufstufen und erst ab 5 m wieder ab; dann hebt jeder Gang auf dem Gehweg
   ganze Häuser. Empfehlung: so lassen, der Anlass für eine Spanne ist entfallen.
2. **Wie streng gilt „weniger als 1 m“ beim Aufstufen unterwegs?** Vorläufig
   waagerecht, in mindestens 99 % der Fälle, nie über 1,5 m. Räumlich gemessen
   hielte die Treppe die 99 % nicht (98,4 %). Hart unter 1 m hieße, dass schon die
   Linie von LOD 2 Möbeln ausweichen muss. Empfehlung: so lassen.
3. **Darf jemand kurz hinterhereilen?** Wer kurz vor der Ankunft aufgestuft wird,
   geht mit Höchsttempo (3,6 m/s) weiter, während seine Tätigkeit schon läuft.
   Am gemessenen Tag kamen drei Körper zu spät, um 35, 19 und 6 Ticks, also
   höchstens rund 1,5 s; mit künstlich häufigen Wechseln waren es bis 56 Ticks
   (2,3 s, beides bei 1:12). Bis 12 Ticks kommen auch ohne Aufstufen unterwegs vor (Notiz
   0037). Empfehlung: so lassen.
4. **Passen drei kleine Lesarten bei den Werkzeugen?** Im Szenario ist eine
   einstellige Stunde erlaubt (`"2 4:00"`). Der CSV-Bericht nennt LOD-Werte nur an
   Tagen mit LOD 0. `city_monitor` setzt die Navigation nur, wenn das Szenario
   Intents hat. Empfehlung: so lassen.
5. **Wo liegt der Fokus beim Beobachter?** Vorläufig dort, wo er hinsieht, nicht
   unter der Kamera: Unter ihr liegt oft kein Haus. Empfehlung: so lassen.

## Messwerte

`mini`, Seed 1. Neu erzeugen:
`cargo test --release -p city_headless --test lod0 --test lod_fokus -- --nocapture --test-threads 1`
und `cargo test -p city_scene --test mini_leg_points --test mini_lod_wechsel -- --nocapture`.

**Abstand vom Punkt der Ansicht zum Startpunkt des Körpers** (alle 160 Kanten ×
30 Bewohner × 21 Anteile, 100 800 Proben, keine ohne begehbaren Punkt):

| Kante | waagerecht unter 1 m | größter Wert | räumlich unter 1 m |
| --- | --- | --- | --- |
| Tür | 99,872 % | 1,378 m (`b_flat_6_living → b_stairs_3`) | 99,829 % |
| Gehweg | 99,939 % | 1,151 m (`main_street_east → tram_stop`) | – |
| Treppe | 100 % | 0,794 m | 98,435 % (bis 1,144 m) |
| alle | 99,894 % | 1,378 m | 99,725 % |

**Läufe:**

| Lauf | Aufstufungen (unterwegs) | größter Abstand | größter Verzug |
| --- | --- | --- | --- |
| Kamerafahrt der Abnahme, 04:00–08:00, 05:30–06:00 bei 5× | 667 (41) | 0,518 m | – |
| ein Tag, der Fokus wechselt jede Spielminute | 2 256 (142) | 0,556 m, Median 1 mm | 35 Ticks |
| ein Morgen, 03:30–09:00, der Fokus wechselt alle 10 Spielminuten, dazu alle 40 Ticks alle ab und wieder auf | 4 531 (608) | 0,905 m | 56 Ticks |

- **Kamerafahrt:** Zwei volle Läufe und einer mit Ereignissprung haben an allen 25
  Stellen denselben Hash. Bei 5× läuft der Schedule in 30 Spielminuten 44-mal
  statt 3 600-mal. Das Replay ihres Protokolls (242 Intents) ergibt dieselben 25
  Hashes.
- **Gleicher Ablauf:** Über einen Tag mit 17 Fokusorten ist der maskierte Hash an
  allen 25 Stellen gleich dem Lauf ohne Navigation.
- In den beiden unteren Läufen gab es keinen Abgleich und keine Ersatzstrecke.
- Die Grenze von 64 Ticks Verzug im Test stammt aus diesen Messungen, sie ist
  keine Regel der Simulation.

**Rechenzeit des Wechsels 5× → 1× um 07:30** (Release, je 20 Wechsel für sieben
Lagen von Fokus und Spieler; im Mittel 3,5–19,5 Aufstufungen je Wechsel):

| Lauf | Median je Lage | größter Einzelwert |
| --- | --- | --- |
| Tests nacheinander | 0,37–1,03 ms | 1,6 ms |
| Tests parallel, letzter Stand | 0,57–1,36 ms | 6,0 ms |
| Tests parallel, früherer Lauf | 0,37–1,24 ms | **14,1 ms** (Straße) und 8,5 ms (Bäckerei) |

Die Mediane liegen weit unter dem Projektziel „Tick-Spitze höchstens 8 ms“. Zwei
Einzelwerte lagen **darüber**, beide in demselben der zwei parallelen Läufe. Kurz
davor brauchte dort auch ein Tick ganz ohne LOD 0 20 ms; in sieben anderen
Läufen derselben Messung waren es höchstens 4,4 ms. Das spricht für Last auf der
Maschine, bewiesen ist es nicht. Am gemessenen Code hat sich zwischen den Läufen
nichts geändert. Betroffen wäre ein einzelner Tick beim Zurückschalten auf 1×.
Das Betreten eines Hauses hebt ähnlich viele Bewohner auf einmal, ist aber nicht
eigens gemessen.

**Blickpunkt des Beobachters** (alle Häuser, 4 Richtungen; Blicke durch ein
anderes Haus zählen nicht mit). „Zuerst“ ist die erste Fassung, die ohne Schnitt
nur den Boden des Erdgeschosses kannte und mit Schnitt nur den des gewählten
Stockwerks:

| Probe | zuerst | jetzt |
| --- | --- | --- |
| Blick auf den obersten Boden, falsches oder kein Haus: 30° geneigt | 7 162 von 15 494 | 0 |
| 45° | 5 048 von 17 280 | 0 |
| 60° | 3 598 von 17 792 | 0 |
| 75° | 2 764 von 18 024 | 0 |
| Kamera auf Augenhöhe in Haus A, kein Schnitt: Fokus nicht in Haus A | 25 von 48 | 0 |
| Bäckerei Di 07:05, Schnitt 1. oder 2. OG: Bewohner darin in LOD 0 | 0 von 3 | 3 von 3 |

Den Blickpunkt zu bestimmen kostet 0,8 bis 2,4 µs je Frame. Die Messprobe ist
nicht eingecheckt; die Regel sichert der Test `oberstes_stockwerk_von_aussen`.

**Kosten in der Ansicht:** In der Bäckerei Di 07:00 bei 1×, mit im Mittel 5,5
Bewohnern in LOD 0, braucht der Takt je Frame im Mittel 0,06 statt 0,008 ms,
höchstens 4 ms. Gemessen ohne Bild, vor der Änderung am Blickpunkt und bei 1:12;
seit Notiz 0038 rechnet 1× ein Viertel mehr Ticks je Echtsekunde.

**Dauerlast** von 07:30 bis 08:30 je Tick: Median 5–13 µs mit Fokus gegen
1,5–2,7 µs in LOD 2, 99 % der Ticks unter 0,34 ms, der größte 2,1 ms.

## Alternativen

- **Stufe aus Kamera oder Sichtbarkeit:** Der Verlauf hinge an der Bildrate, ein
  Replay wäre nicht möglich.
- **Stufe aus der Lage des Körpers:** Körper und Simulation queren eine Tür zu
  verschiedenen Zeiten, die Stufe flackerte.
- **Ereignissprung auch mit Fokus:** Wer den Umkreis zwischen zwei Ereignissen
  erreicht, würde im Sprunglauf später gehoben als im vollen Lauf.
- **Aufstufen erst am nächsten Ort** statt mitten auf der Kante: Bis zu 173 Ticks
  lang (eine Treppe, rund 7 s bei 1:12) glitte neben dem Spieler jemand auf der
  geraden Linie von LOD 2.
- **Fokus in Metern als Kommazahl im Protokoll:** Schreiben und Lesen müssten
  bitgleich runden. Ganze mm sind es von selbst.

## Folgen

- Im Spiel bei 1× mit Fokus rechnet die Simulation jeden Tick. Ab 5× und in
  Läufen ohne Fokus greift der Ereignissprung wie bisher.
- **Ergänzt 0037:** Die Sprungsperre gilt schon mit einem Fokus, nicht erst mit
  einem Körper. `city_headless --nav grid` hebt Bewohner, wenn das Szenario einen
  Fokus setzt. `set_full_for_test` hält sie in LOD 0.
- Haupt-Hashes, Snapshots und vorhandene Szenarien sind unverändert.
- **3.6 (Festhänger, Notiz 0042):** Kein Körper löst in der Simulation einen Umweg
  oder Abbruch aus. Der Vergleich mit LOD 2 gilt deshalb weiter für jeden Lauf.
- **Offen:** die fünf Fragen oben. Die Aufnahme einer Fahrt steht in Notiz 0041.
  Ein Zwischenspeicher für geöffnete Kacheln in
  `city_nav_grid` lohnt sich nach diesen Medianen noch nicht.
