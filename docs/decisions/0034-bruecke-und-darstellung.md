# 0034 – Brücke und Darstellung in LOD 2

- **Status:** vorgeschlagen
- **Datum:** 2026-12-21
- **Phase:** 3 (M3, Aufgabe 3.3)
- **Bezug:** 0033 (Graubox-Geometrie), 0006 (Ortsgraph), Issue #118; Projektplan
  „im `FixedUpdate` getaktet“ (`projektplan.md:1267`)

## Kontext

Bis 3.1a zeigte `city_view` nur das leere Viertel. Für den ersten sichtbaren
Schnitt von M3 soll die Ansicht dieselbe Simulation rechnen wie
`city_headless` und `city_monitor` und die Bewohner im Viertel zeigen, bevor
es LOD 0 und Raster-Navigation gibt (3.4, 3.5). Dafür braucht es einen Takt,
der vom Zeitfaktor abhängt, eine Darstellung der Agenten in LOD 2 und einen
Aufnahme-Modus, mit dem Peter Bilder ohne eigenen Build sieht.

Die Ansicht darf den Zustand nur lesen. Sie ändert ihn ausschließlich über
Intents, sonst wäre ein Lauf mit Ansicht nicht mehr mit einem Headless-Lauf
vergleichbar.

## Entscheidung

**Laden.** `city_view` lädt Content und Szenario wie `city_monitor`
(`--content`, `--scenario`, sonst das Mini-Viertel mit Seed 1), legt
`SimWorld` als Bevy-Ressource `Sim` an und spult vor dem ersten Frame bis
zur Startzeit vor. Start ist Tag 2 (Dienstag) 03:30 bei 5×; `--day`, `--at`
und `--tick` setzen eine andere Startzeit. Nachtrag 2026-12-27: So beginnt seit 4.1
`--beobachter`, ohne Optionen beginnt das Spiel (Notiz 0050).

**Takt (E6).** Ein System in `Update` vor allen Darstellungssystemen:

1. Ein Zeitfaktor-Wechsel (Tasten 1–5) geht als
   `push_intent(now, SetTimeScale(s))` an die Simulation. Pause (Leertaste)
   ist kein Intent; ohne Ticks ändert sich der Zustand nicht.
2. Ganzzahliger Akku in Nanosekunden mal Ticks je Sekunde (u128):
   `acc += dt_ns × ticks_per_real_second`, `n = acc / 10⁹`, Rest bleibt
   stehen. So ist die Tickzahl exakt nachrechenbar (600 Frames à
   16 666 667 ns ergeben genau 300 Ticks bei 1×); ein f64-Akku könnte über
   lange Läufe durch Rundung driften.
3. `run_until(now + n, true)`; der Rest `acc / 10⁹` ist der Anteil für die
   Darstellung (`scene_time = now − 1 + Anteil`).
4. „Max“ (`TimeScale::Headless`) rechnet in Stücken von 600 Ticks
   (5 Spielminuten), bis 8 ms Wanduhr je Frame verbraucht sind.
5. Höchstens `4 × ticks_per_real_second` Ticks je Frame (4 s Echtzeit,
   bei 1× also 120 Ticks); der Überschuss nach einem Hänger wird verworfen
   und gezählt.

**Abweichung vom Projektplan:** Der Takt läuft in `Update`, nicht im
`FixedUpdate`. Die Tickzahl folgt aus Wanduhr und Zeitfaktor;
`FixedUpdate` bräuchte je Stufe einen eigenen Takt (30 Hz bei 1×, 3600 Hz
bei 120×). Für das Ergebnis sollte das gleich sein, weil der Zustand nur von
Ticks und Intents abhängt. Geprüft ist die Brücke selbst, nicht der
Vergleich mit `FixedUpdate`: `bridge_ticks_match_headless` fährt sie mit
fester Schrittweite durch Max, 1×, 5×, 20× und Pause, erwartet genau 60,
300 und 1200 Ticks je 120 Frames und bei Max Vielfache von 600 Ticks je
Frame, merkt sich vor jedem Wechsel selbst den Tick und spielt diese Liste
in einer zweiten `SimWorld` mit einem `run_until` nach; beide Hashes sind
gleich. Damit ändert die Stückelung der Ticks auf Frames nichts, und jeder
Intent trägt den Tick des Wechsels. `pause_does_not_catch_up` zeigt, dass
nach einer Pause nichts nachgeholt wird.

**Darstellung in LOD 2 (E4, E5).** `city_scene` liefert je Frame die Posen
(fester Standpunkt je Agent und Ort, Kante als zwei gerade Stücke über den
Portalpunkt).

- **Nachtrag 2026-12-22, am Slot:** Wer etwas tut, ansteht oder auf Mitakteure
  wartet, steht, sitzt oder liegt auch in LOD 2 an seinem Slot, mit dessen Blick.
  Am Standpunkt sind nur noch Untätige. Vorher standen dort alle, und beim
  Wechsel zwischen 1× und 5× sprang jeder vom Slot zum Standpunkt oder zurück
  (Peters Bäcker stand am Herd und plötzlich mitten im Raum, 3,8 m entfernt).
  - Die Regel ist dieselbe wie beim Aufstufen (Notiz 0040): Die Szene zeigt den
    Körper, den `promote` dort anlegen würde. `SimWorld::resting_body` liefert ihn
    und liest nur; Zustand, Hash und LOD-Zuweisung ändern sich nicht.
  - Ohne Navigation (`set_nav`) kennt die Simulation keinen Slot-Punkt. Dann
    bleibt der Standpunkt.
  - Der Zähler „LOD 0“ zählt weiter nur echte Körper.
  - Die Serie `m3.txt` sieht seitdem anders aus. Wer an der Theke bedient, steht
    dicht vor der Rückwand des Ladens; die Kamera von Süden sah ihn nicht mehr.
    Die beiden letzten Bilder schauen deshalb von der Straße her.
  - **Folge:** Wege führen in LOD 2 weiter von Standpunkt zu Standpunkt. An
    Ankunft und Aufbruch springt die Szene deshalb jetzt zwischen Slot und
    Standpunkt. Gemessen am Dienstag (`mini`, Seed 1) an den Tick-Grenzen, Sprünge
    über 0,5 m:

    | Szene in LOD 2 | je Spieltag | Median / größter |
    | --- | --- | --- |
    | alle am Standpunkt (vorher) | 1 (Abbruch unterwegs) | 5,5 m |
    | am Slot (jetzt) | 1 016 | 3,0 / 6,0 m |
    | beim Aufstufen, alle 2 Minuten jeder einmal, vorher → jetzt | 15 737 → 38 | – |

    Neu erzeugen: `cargo test -p city_scene --test mini_lod2_slots -- --nocapture`.

- **Nachtrag 2026-12-22, weiche Übergänge** (`city_view::glide`): Springt die Lage
  eines Bewohners in der Szene weiter, als er in den seither gerechneten Ticks
  gehen kann, gleitet er in 0,25 Echtsekunden vom letzten Bild zur neuen Stelle,
  stehend, und endet genau auf der Szene. Das gilt für Ankunft und Aufbruch in
  LOD 2 und für Gehende beim Wechsel der Stufe (Notiz 0040).
  - Kapseln, Schilder und Folgekamera sehen dieselbe geglättete Lage. Die
    Simulation und `city_scene` wissen davon nichts.
  - **Zwischen zwei Aufgaben** ist jeder mindestens einen Tick ohne Task. Er
    bleibt dann bis zu zwei Ticks, wo er war, statt zum Standpunkt und zurück zu
    zucken. Von den 1 016 Sprüngen bleiben so 750 Übergänge und ein harter Sprung.
    Pausiert man genau in dieser Lücke, steht er bis zum Ende der Pause dort.
  - **Kein Gleiten** über mehr als 6,75 m, in ein anderes Stockwerk, beim ersten
    Erscheinen, in Aufnahmen und bei 120×. Dort springt also weiter jeder, der
    ankommt oder losgeht.
  - **Warum 6,75 m:** Morgens geht es im Wohnzimmer oft 6,503 m weit zum
    Kühlschrank. Bei 6,5 m sprang dort jeder. Es bleiben bei Seed 1, 2 und 3 je
    Tag 1, 0 und 1 harte Sprünge (8,25 m zum Kühlschrank, 6,78 m in der
    Bäckerei). Neu erzeugen für Seed 1:
    `cargo test -p city_view ein_tag_im_zeitraffer -- --nocapture`.
  - **Untätige** stehen in LOD 2 am Standpunkt. Wer in LOD 0 einem anderen
    ausweicht, rückt beim Wechsel der Stufe um dieses Stück, bis zu 1 m. Auch das
    gleitet.
  - Der Übergang ist gerade und kann durch Möbel führen, in einer Wohnung auch
    durch eine Wand.

- **Nachtrag 2026-12-26, Angaben für Figuren** (Issue #210, Notiz 0054):
  `AgentVisual` nennt zusätzlich, was animierte Figuren brauchen. Die Kapseln
  lesen davon nichts, das Bild bleibt gleich.
  - `gender` aus der `Identity`.
  - `action`: Animations-Tag, Objekttyp, Slot, Beginn und geplantes Ende der
    laufenden Interaktion. Bei mehreren Akteuren zählt der Tag des eigenen Slots
    (an der Theke `counter_buy` und `counter_serve`). Bei losen und getragenen
    Gegenständen fehlen Objekt und Slot.
  - **Wer geht, tut nichts.** In LOD 0 läuft eine Interaktion oft schon, während der
    Körper noch zum Slot geht. Bis dahin fehlt `action`, wie auch Sitzen und
    Liegen erst am Slot beginnen; `started_at` liegt dann in der Vergangenheit.
    Manche sehr kurze Interaktion (Snack nehmen) ist vorher zu Ende und erscheint
    nie als `action`.
  - `walked`: waagerechte Strecke in Metern auf der laufenden Kante, in LOD 0 auf
    dem Weg des Körpers, auf jedem Weg neu ab 0. Fehlt sie, steht er, auch vor
    einer verschlossenen Tür. Das Gleiten der Ansicht zählt nicht dazu.
  - `figure(AgentId, Gender)` wählt aus einer festen Liste je Geschlecht (6 Männer,
    5 Frauen aus Notiz 0054). Gespeichert wird nichts; Laden und der Wegzug anderer
    ändern nichts. Nur anhängen; auch das ändert einmalig die Zuordnung.
  - **Vorläufig, Frage an Peter:** Soll die Kleidung zur Rolle passen? Gebaut ist
    nein, sonst wechselte jemand mit dem Job sein Aussehen. Ein Pendler kann also
    im Farmer-Hemd zur Arbeit gehen.
  - **Vorläufig, Frage an Peter:** „Beach“ fehlt in der Liste, es ist Spätherbst.

- **Standpunkt** (`city_nav::motion::standpoint`): Mittelpunkt plus ein
  Versatz von höchstens 1,5 m je Achse auf einem Raster von 0,25 m, aus
  einem zustandslosen SplitMix64 über `(AgentId, PlaceId)`. Das ist kein
  Zufallsstrom und verbraucht nichts aus `agent_rng` (E22); solange er nur
  die Darstellung bestimmt, ist er keine Ausnahme von der Regel „Zufall nur
  über `agent_rng`“. Ab 3.5 bestimmt er `Body.pos` und damit den Hash; die
  Ausnahme steht dann in Notiz 0037, und die Funktion wandert nach
  `city_core`.
- **Abweichung vom Entwurf §1.4:** Standpunkte meiden Treppen. Ohne diese
  Regel lagen in Treppenhäusern und im Keller je Ort 14 bis 22 von
  30 Standpunkten auf der Treppen-Grundfläche (Stufen im unteren, Loch im
  oberen Ort). `SceneLayout` sperrt deshalb je Ort die Grundflächen der
  Treppen aus `city_graybox`. Liegt der Rasterpunkt aus dem Hash näher als
  0,3 m daran, fällt die Wahl gleichverteilt (zweiter SplitMix64-Schritt)
  auf einen freien Rasterpunkt im Feld von ±1,5 m. Ist dort keiner frei,
  gilt der freie Rasterpunkt im Rechteck, der dem Mittelpunkt am nächsten
  liegt, sonst der Mittelpunkt. In `mini` reicht überall das Feld. Für
  alle anderen Orte bleibt jeder Standpunkt, wie er war. Weil der
  Standpunkt ab 3.5 in den Hash eingeht, gehört die Regel vor 3.5
  festgelegt; sie liegt in `city_nav`, nicht in `city_graybox`
  (Abhängigkeitsregel). `city_view` hält eine Kapsel je `AgentId` (1,8 m, mit Nase für
die Blickrichtung, Farbe nach Rolle), legt sie beim ersten Erscheinen an,
blendet sie mit dem Stockwerk-Schnitt aus und löscht sie, wenn der Agent aus
`AgentIndex` verschwindet. Tram und Außenwelt bleiben unsichtbar.

**UI (E8).** Bevy-UI mit `UiTargetCamera`, damit Beschriftungen und Overlay
auch im Aufnahme-Bild erscheinen; kein egui im Spiel. Beschriftung
„Vorname · Tätigkeit“ (bei doppeltem Vornamen „Peter S.“) bis 40 m Abstand
(statt 30 m, damit die Übersicht über die Straße noch Namen zeigt), verdeckt durch die gezeigten Graubox-Teile
(Strahl zum Kopf gegen die Boxen), sich überlappende Schilder stapeln nach
oben. Oben links stehen Wochentag, Uhrzeit, Zeitfaktor und Schnitt, oben rechts
auf Tastendruck Bildrate, Zähler (sichtbar, unterwegs, Außenwelt) und Tick;
„sichtbar“ zählt alle Kapseln im Viertel, auch die über dem Schnitt. Aufteilung
und Tasten: `docs/compat.md`, „Anzeige“. Im Aufnahme-Modus zeigt die Uhr
Sekunden, die Bildrate fehlt. Schrift ist Hack aus
`epaint_default_fonts` (schon im Lockfile über egui), weil die eingebaute
Schrift von Bevy nur ASCII kann.

**Aufnahme-Modus (E9).** `--shots DATEI --out ORDNER` nimmt eine Serie auf:
je Zeile Tag, Uhrzeit, Kamera (Kamerapunkt, `x,y,z,yaw,pitch` oder
`folge:NAME[@dx,dy,dz]`), Stockwerk (`alle`, Zahl, `auto` mit Folgekamera)
und Dateiname. Die Simulation steht während der Aufnahme; vor jedem Bild
rechnet sie mit `run_until(…, true)` bis zur Zeile, und das Bild wird erst
nach 3 Frames ohne ausstehende Pipeline geschrieben. Exit-Code 3, wenn ein
Bild fehlt, fast nur Himmel zeigt oder der Bewohner hinter `folge:` zur
Aufnahme unsichtbar ist (Außenwelt, Tram; die Kamera bliebe stehen).
`--day`, `--at`, `--tick` und `--scale` lehnt `--shots` ab. Die Serie „Bäcker-Morgen“ liegt in
`crates/city_view/shots/m3.txt` (15 Bilder, Peter Schwarz von 02:00 bis
07:05). Die Folgekamera gibt es auch interaktiv (`--cam folge:NAME`), sie
endet mit einer Flug- oder Kamerapunkt-Taste.

**Sonnenbahn und Raumlicht** (Nachtrag 2026-12-23, Issue #126,
`city_scene::light`): Regeln in ganzen Zahlen; wie sie ins Bild kommen,
steht in Notiz 0044. Die Simulation liest sie nicht.

- `sky` gibt zu jeder Uhrzeit Helligkeit draußen, Höhe und Richtung der Sonne
  aus einer festen Tabelle, jeden Tag gleich: Mitte November auf 52,5° Nord,
  Mittag genau um 12:00 (wahre Sonnenzeit, nicht die Uhr in Berlin). Aufgang
  07:43, Untergang 16:17, dunkel von 17:00 bis 07:00.
- `room_lights` sagt je Raum, ob Licht brennt: wenn jemand Waches darin steht und
  Helligkeit draußen × Tageslichtanteil (Notiz 0033) unter 150 ‰ liegt, oder
  wenn ein Laden offen ist, auch leer. Laden ist jeder öffentliche Raum mit
  Öffnungszeiten.
- Es zählt, wo der Fuß steht (`SceneLayout::place_at_mm`), nicht der Ort im
  Zustand: Der ist unterwegs noch der alte. Auf Treppe und Podest gilt der untere
  Ort, erst auf den letzten 10 cm der obere.

**Festgelegt (Peter, 2026-12-22):** Schlafende zählen nicht als Belegung; Schwelle
150 ‰. Vorläufig, Frage an Peter:

- Datum und Breite der Sonnenbahn, Mittag genau um 12:00
- Tafel und Maklerbüro als Läden
- Ladenlicht nach den Öffnungszeiten, auch wenn die Simulation einmal einige
  Minuten früher für Kunden schließt
- Wer auf einer Treppe ist, macht nur unten Licht, bis kurz vor dem oberen Boden

## Alternativen

- **`FixedUpdate` wie im Projektplan:** ein Takt je Zeitfaktor oder viele
  Ticks je Fixed-Schritt; mehr Aufwand ohne anderes Ergebnis.
- **f64-Akku:** einfacher, aber nicht exakt nachrechenbar (siehe oben);
  der Vergleich mit Headless bräuchte dann eine Toleranz.
- **egui für Overlay und Beschriftung:** schneller gebaut, landet aber nicht
  im Aufnahme-Bild und widerspricht 3.9.
- **Start 04:30 (E18):** Der Bäcker mit Seed 1 steht um 03:46 auf und geht
  um 04:47 los. Bei 5× ist eine Sekunde eine Spielminute; ab 03:30 steht er
  nach etwa 16 s auf und bricht nach etwa 77 s auf. Bei 04:30 sähe man
  vom Morgen in der Wohnung nur noch die letzten Minuten. (Nachtrag #115,
  Notiz 0039: Mit den neuen Wegkosten steht er um 03:49 auf und geht um
  04:50 los, ab 03:30 also nach etwa 20 s bzw. 80 s.)

## Nachtrag: Figuren statt Kapseln (#210, 2026-12-26)

Seit Notiz 0056 sind Bewohner Figuren, sobald deren GLBs gebaut sind. Mit `--kapseln` und ohne
GLBs ändert sich nichts gegenüber dem Text oben.

- **Die Kapsel bleibt für alle bestehen.** Hat jemand eine Figur, ist sie nur unsichtbar;
  immer ist genau eine von beiden gemeint, auch hinter dem Schnitt. Fehlt eine Figur oder
  die freie Spalte in der Lichttextur, bleibt die Kapsel genau dort, wo sie mit `--kapseln`
  steht.
- **Schild und Fadenkreuz folgen dem, was man sieht.** Eine stehende Figur hat die Maße der
  Kapsel, auf der Höhe ihres Platzes. Im Sitzen und Liegen misst die Ansicht beim Start je
  Outfit von den Füßen bis zum Kopf, im ersten Bild des Clips. Über Liegenden steht das
  Schild über der Körpermitte. Wer kniet, wird wie Sitzende gemessen.
- **Haltung:** Jede Figur entsteht im ersten Bild von `Idle_Loop`. Danach bewegt sie sich
  mit ihrem Bewohner (Notiz 0054).
- **Das letzte Stück zum Slot** (`AgentVisual::slot_step`): In LOD 0 meldet die Szene, wenn
  ein Körper auf dem festen Stück zum Slot geht, samt Slot und Animations-Tag, oder wenn er
  von dort kommt. Am Bett bleibt die Figur damit vor dem Möbel (Notiz 0054). Kapseln nutzen
  es nicht, `action` und `walked` sind unverändert.
- **In der Pause ruht auch das Gleiten**, aber nur mit Figuren. Sonst rutschte jemand mit
  stehenden Beinen weiter. Kapseln gleiten wie bisher zu Ende.
- **Die Begrenzung einer Figur folgt ihrem Skelett.** Sonst gälte die Lage, in der das
  Mesh gebaut ist, und die Figur verschwände am Bildrand zu früh.
- **Den Schatten wirft eine grobe Form** am selben Skelett, nicht die Figur selbst, wie bei
  den Möbeln (Notiz 0055). Die Kamera sieht sie nicht. Sie hat rund 600 Dreiecke statt
  der vollen Stufe, und die Schattenkarte zeichnet sie in bis zu zwei Stufen. Im
  Tageslicht weichen die Bilder um höchstens 10 von 255 ab, am Rand des Schattens und an
  der Grenze zwischen Licht und Schatten auf der Figur (Lavapipe, Kunstfiguren).
- **Auch wen der Schnitt verbirgt, der wirft am Tag Schatten**, wie die verborgenen Wände
  und Decken um ihn (Notiz 0044). Bei verborgenen Kapseln und Möbeln ist das nicht so.
  Vorläufig, siehe Frage 2.
- **Weiter weg genügen gröbere Formen** aus derselben Datei. Dabei wechselt nur das Mesh
  (Notiz 0054, Entfernungsstufen).
- Zieht ein Bewohner weg, gehen Figur, Material und Spalte in der Lichttextur mit.

**Vorläufig, Fragen an Peter:**

1. Die Farbe der Rolle fällt am Körper weg. Empfehlung: so lassen. Die Kapsel zeigt sie
   weiter, und bei Bedarf käme ein Farbpunkt ans Schild.
2. Sollen Figuren am Tag auch dann Schatten werfen, wenn der Schnitt sie verbirgt?
   Empfehlung: ja, wie bei Wänden und Decken. Es kostet Schattendreiecke auch für
   verborgene Stockwerke. In sechs Probebildern mit Schnitt war kein Unterschied zu sehen.

## Folgen

- Die Simulation bleibt unverändert; Hashes und Snapshots sind gleich.
- Erkenntnisse aus der Serie und dem Review:
  - Der Treppenabschnitt ist in LOD 2 ein gerader Weg durch die
    Treppengeometrie; zeitweise steckt die Kapsel unter dem Lauf. Die
    Standpunkte liegen jetzt neben der Treppe, der Weg zwischen ihnen
    bleibt gerade, und die Höhe ändert sich linear über den ganzen Weg:
    Neben der Treppe steckt die Kapsel am Anfang deshalb bis rund 1 m im
    Boden des oberen Stockwerks, am Ende schwebt sie bis rund 1 m über dem
    unteren (Serie, Bilder 06 und 07). In LOD 2 bleibt das offen (F7); in
    LOD 0 geht der Körper seit 3.4 eigene Wege über die Treppe (Notiz 0037).
  - Beim flachen Anlauf auf eine Tür schneidet die Kapsel (Radius 0,28 m)
    die Wand neben der Öffnung, nur unterwegs (Review-Scan über drei Tage
    vor der Treppen-Regel: rund 10 000 Posen, mit der Mittellinie in der
    Wand 226). Das ist ein Artefakt der geraden
    Stücke in LOD 2 und bleibt so; Anlaufpunkte vor und hinter der Tür
    gehören zur Wegführung in LOD 0 (3.4).
  - Ein Abbruch unterwegs lässt die Kapsel springen: Die Simulation lässt
    den Agenten am Ausgangsort (`Location`), sein Task endet mit
    `InterruptedBy`/`Aborted`, die Kapsel steht danach wieder auf ihrem
    Standpunkt dort. Mit Seed 1 geschieht das in drei Tagen einmal (Mi
    07:50, Peter Schwarz, auf dem Weg zum Ofen von einer wartenden Kundin
    unterbrochen, 1,5 m; seit #115 ebenfalls einmal, Di 12:38, Tobias
    Becker auf dem Weg zum Personalessen).
    `every_capsule_is_continuous_across_ticks` prüft Mo–Mi an jeder
    Tick-Grenze, lässt als Sprung nur einen solchen Abbruch zu und
    verlangt mindestens einen, damit die Ausnahme wirklich geprüft wird.
    Für 3.5 vorgemerkt: Wo steht der Körper nach einem Abbruch mitten in
    der Kante, an der erreichten Stelle oder wieder am Ausgangsort?
  - Der Umweg über die Straßenmitte (#115, F7) war deutlich sichtbar: Für
    7 m Querung lief der Bäcker zur Mitte bei x = 33,5 und zurück. Behoben
    mit #115 (Notiz 0039): Die Straße ist in Abschnitte von 22 m geteilt,
    der Bäcker quert bei x = 11; die Serie `m3.txt` zeigt das in den Bildern
    09–11.
  - Zwei Bewohner heißen Peter (ebenso Jasmin). Die Beschriftung hängt bei
    doppeltem Vornamen den Anfangsbuchstaben des Nachnamens an („Peter
    S.“), `folge:` nimmt auch `Vorname_Nachname` oder eine `AgentId`.
- Der Executor (E17, R1) ist nicht Teil dieses Schnitts; der Test prüft nur
  Takt und Stückelung der Brücke.
- Unter Lavapipe (Software-Vulkan) dauert ein Frame der Ansicht etwa
  90–110 ms; das sagt nichts über echte GPUs. Die 60-FPS-Messung folgt in
  3.9 (F9).
- Aufnahmen in CI (F3) und Begleitdateien mit Pixelprüfung folgen nach der
  Abnahme in einem eigenen PR.
