# 0041 – First-Person-Controller

- **Status:** vorgeschlagen
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Issue #122)
- **Bezug:** 0033 (Graubox, Podesttreppe), 0034 (Brücke und Zeitfaktor), 0035
  (Möbel und Kollider), 0036 (Raster-Navigation), 0037 (Bewegung in LOD 0),
  0039 (Lauflänge der Treppen)

## Kontext

Der Spieler soll das Mini-Viertel zu Fuß begehen: Treppen, Türen, Läden. Die
Simulation bleibt headless und erfährt nur seine Pose (`Intent::PlayerPose`).
Avian 0.8 liefert mit `MoveAndSlide` das Gleiten an Flächen, aber keinen
Fußgänger. Schwerkraft, Hanglimit, Bodenhaftung und Tempo auf Schrägen sind
unsere Sache.

## Entscheidung

### Körper

- Der Spieler ist **kein Körper** der Physik. `walk_step` in `city_physics`
  bewegt eine Kapsel gegen die statischen Kollider und gibt den neuen Zustand
  zurück. So bestimmt nur ein Schritt den Ort, und die Tests brauchen kein
  Fenster.
- Kapsel 0,6 m breit und 1,75 m hoch, **einschließlich 10 mm Haut**, die sie zu
  jeder Fläche hält. Der Zustand nennt den **Fuß** (Unterkante mit Haut), die
  Pose im Intent die **Augen** 1,65 m darüber.
- Gehen 1,875 m/s wie die Bewohner, mit Umschalt 3,75 m/s (bis Notiz 0038: 1,5 und
  3,0 m/s), Anlaufen und Bremsen 12 m/s². Kein Springen, kein Ducken.
- Fester Schritt mit **64 Hz** (`FixedUpdate`). Der Blick folgt Maus und
  Pfeiltasten je Frame, die Kamera liegt zwischen den letzten beiden Schritten. Bei 30, 60 und
  144 Bildern je Sekunde ergeben gleich viele Schritte bitgleiche Orte.

### Boden, Schräge, Fall

- **Hanglimit 45°.** Steilere Flächen sind am Boden Wände, und zwar senkrecht
  auf der Fläche, auf der der Spieler steht, nicht lotrecht. Der Unterschied
  zählt auf Treppen: Der Kopf streift die Unterkante des Laufs darüber, und gegen
  eine lotrechte Wand liefe er dort fest. Die Treppenrampen haben 31,2°.
- **Bodenhaftung 0,10 m:** Wer stand, wird nach dem Gleiten bis zu 0,10 m nach
  unten gesetzt. Rennend treppab sind je Schritt 30 mm nötig.
- **Tempo gilt entlang der Fläche**, damit eine Treppe so lange dauert wie bei
  den Bewohnern (Notiz 0039). Der Übergang je Schritt:

  | vorher | nachher | Tempo danach |
  | --- | --- | --- |
  | Boden | Boden | Länge entlang der Fläche, Richtung im Grundriss |
  | Boden | Luft | waagerechter Anteil; der Fall beginnt bei null |
  | Luft | Boden | waagerechter Anteil; die Fallgeschwindigkeit entfällt |
  | Luft | Luft | echte Geschwindigkeit, nie aufwärts; Ausnahme: Klemmenregel |

- In der Luft 9,81 m/s², höchstens 20 m/s. Unter −8 m geht es zurück auf den
  letzten Punkt mit Boden, mit einer Warnung im Log. Die Kamera springt dabei
  und fährt nicht durch das Viertel.
- **Kanten:** keine eigene Stufenlogik. Die Halbkugel rollt immer über Kanten bis
  85 mm, gerade und schräg, gehend und rennend. Bis 100 mm hängt es davon ab, wie
  die Schritte zur Kante liegen; Höheres ist eine Wand. Vor #195 ging es gerade
  meist bis 95 mm, schräg bis 110 mm.
- **Gelände:** Der Boden um die Häuser hat jetzt einen Kollider. Mesh und
  Kollider liegen auf **−50 mm** (vorher nur ein Mesh auf −120 mm). 50 mm
  steigt die Kapsel in beide Richtungen, 120 mm nicht. Am Rand des Geländes
  steht keine Wand, wer darüber geht, fällt und kommt zurück.

### Regeln an Wänden und Kanten

- **Fugenregel:** An der Fuge zweier bündiger Wandteile meldet Avian die Kante
  des Nachbarteils als schräge Fläche, mit der Wand zusammen ein V. Flächen, die
  weniger als 15,5° von der zuerst berührten abweichen, zählen deshalb nicht
  (geometrisch höchstens 14,6°). Dasselbe gilt für zu steile Flächen gegenüber
  dem Boden, sonst hält am Kopf einer Rampe die Kante des Podests jeden auf, der
  an der Wand entlang drückt. Dazu steht `plane_similarity_dot_threshold` auf
  1,0, sonst fasst Avian Flächen vorher selbst zusammen.
- **Klemmenregel:** Wer in der Luft zwischen Kante und Wand aufliegt, behält
  sein waagerechtes Tempo und kommt heraus, aber **nur unterhalb des letzten
  sicheren Punkts**. Ohne diese Grenze liefe er steile Flächen hinauf.
- **Anliegende Wände** (#195): Avian sucht je Schritt nur um die Haut weiter, als der
  Weg lang ist, hält aber `Haut / sin(Winkel)` Abstand entlang des Wegs. Wer schon an
  einer schräg getroffenen Wand anlag, wurde deshalb erst ab einem gewissen Tempo
  gebremst (Ecke von 40°: 1,2 m/s). Bis dahin wuchs das Tempo in die Wand, und das
  Auflösen des Eindringens schob den Fuß jedes Mal zurück. Jetzt nimmt `walk_step`
  vor dem Gleiten heraus, was in Wände geht, die höchstens 1 mm über die Haut hinaus
  entfernt sind; nur die Lücke selbst darf noch zugehen. Beschleunigt wird am Boden
  auf der Fläche statt im Grundriss.
- **Gang statt Ecke** (#195): Stehen sich zwei anliegende Wände bis auf 10° gegenüber,
  zählen sie als genau gegenüber. Am Eingang eines Gangs, der so breit ist wie der
  Spieler (0,6 m, das Mindestmaß `SLOT_CLEARANCE_MM`), drücken beide Kanten bis zu 4,7°
  zurück und hielten ihn sonst wie eine Ecke fest. Der Preis: In Ecken unter 10°
  zittert der Fuß weiter wie vor #195, rennend bis zu 33 mm (vorher bis 30 mm).
- **Haften ohne Einsinken** (#195): Die Suche nach unten trifft gedrehte Flächen nur
  auf 1 bis 2 mm genau. Sinkt der Fuß dabei in die Haut, hebt ihn `walk_step` um das
  gemessene Stück senkrecht an, sonst rutschte er im nächsten Schritt hangabwärts.
- **Im Körper steckend** (#195): Überlappungen ab 0,5 m löst Avian nicht auf und
  meldet in jedem Durchlauf einen Treffer ohne Weg. Ist dabei noch Tempo übrig, macht
  `walk_step` den Schritt selbst. Im Viertel kommt das beim Gehen nicht vor, nur in
  Ecken unter 10° und wenn jemand in einen Körper hineingesetzt wird.
- **`collision_distance` nicht verwenden:** Das Feld von `MoveHitData` enthält in
  Avian 0.8.0 die Suchlänge statt des Abstands. Es zählt nur `distance`.

### Pose und Protokoll

- In First-Person bei 1× sendet der Takt **je gerechnetem Tick eine Pose**, auch
  im Stand. Rechnet ein Frame mehrere Ticks, bekommen alle dieselbe Pose. Ohne
  First-Person entsteht keine; Tests und Prüfsummen bleiben gleich.
- Gesendet wird nur über `Clockwork::send`. Es rundet den Intent
  (`Intent::quantized`), protokolliert den gerundeten Wert und sendet ihn. Der
  Blick liegt danach in −180°…180° (Yaw, ohne 180°) und ±89° (Neigung).
- Das volle Protokoll mit einem Hash alle 1 200 Ticks führt das Spiel nur mit
  `--record` (nächster Abschnitt).
- Vor dem ersten Boden unter dem Startpunkt steht der Spieler still und sendet
  nichts: Der Kollider-Baum ist in den ersten Schritten leer.

### Aufnahme (`city_view --record DATEI`)

Die Aufnahme schreibt das volle Protokoll in eine Datei;
`city_headless --replay` rechnet sie nach (Format und Exit-Codes in Notiz 0040).

- **Abschnitte:** Geschrieben wird von Hash zu Hash, also alle 1 200 Ticks. Bei
  1× sind das 40 s und rund 63 KiB. Nach einem Absturz oder `kill` fehlt
  höchstens der letzte Abschnitt.
- **Ende:** Die letzte Zeile ist immer ein Hash. Steht am letzten Tick schon ein
  neuer Intent, rechnet die Aufnahme noch einen Tick weiter. Sonst ändert sie an
  der Simulation nichts.
- **Schreibfehler:** Das Spiel läuft weiter und endet mit Exit-Code 1. Der
  angefangene Abschnitt wird abgeschnitten, der Rest lässt sich nachspielen.
- **Exit-Code 2 vor der Fahrt:** Die Datei gibt es schon, für Kopf und ersten
  Hash ist kein Platz, oder das Szenario hat mehrere Kopien des Viertels (dafür
  kennt das Replay keine Navigation).
- **Gültigkeit:** Jede Änderung an Content oder Simulation macht eine Aufnahme
  ungültig. Sie belegt einen Stand und taugt nicht als dauerhafte Prüfung in der
  CI. Dafür stehen die Tests `fahrt_datei_replay` und `replay_gleich`.
- **Strg+C** endet mit Exit-Code 1, mit und ohne Aufnahme. Die Datei ist trotzdem
  vollständig.

**Vorläufig, Fragen an Peter:** Die Fahrt für das M3-Gate wird einmal
nachgespielt und nicht in die CI gelegt. Strg+C bleibt bei Exit-Code 1.

### Ansicht und Takt

- `Tab` wechselt. Das Spiel beginnt zu Fuß in der Bruchbude (Notiz 0050); nur ohne
  Spieler führt `--fp` ins Treppenhaus davor.
  In First-Person sind alle Stockwerke, Decken und Möbel zu sehen, denn ihre
  Kollider sind immer da; C und M ruhen. Der Beobachter bekommt seine Kamera und
  seinen Schnitt zurück, der Spieler wartet am letzten Standort. Wer im Fall
  wechselt, bleibt in der Luft stehen, samt seiner Pose in der Simulation, und
  fällt nach der Rückkehr weiter.
- **Schneller als 1×** steht der Spieler. Ein neuer Druck auf W, A, S oder D geht
  auf 1× zurück, **Umsehen nicht** (Auslegung von „endet bei jeder
  Spielereingabe“ im Projektplan). Pause beendet nur die Leertaste. Mit Spieler beendet
  Gehen damit auch Warten und Schlafen im Zeitraffer, selbst während einer Interaktion;
  Umsehen weiterhin nicht (Notiz 0059).
- Sichtfeld fest **85° waagerecht bei 16:9** (54,5° senkrecht). Der Projektplan
  will 80–90° einstellbar; das kommt mit einem Einstellungsmenü.
- Ohne Fokus ist der Zeiger frei und die Eingabe null.
- **Pfeiltasten** sehen um wie die Maus, mit 90°/s zur Seite und 60°/s nach oben
  und unten in Echtzeit, bei jeder Bildrate gleich weit. Anlass: Peter hat nur
  einen Laptop, und viele Systeme sperren das Touchpad beim Tippen; Gehen und
  Umsehen ging nicht zugleich. Sie wirken auch bei freiem Zeiger, im Zeitraffer
  und in der Pause, aber nicht ohne Fokus. Umschalt ändert nichts. Der Beobachter
  hat sie auch; in der Folgekamera bleiben sie wie die rechte Maustaste ohne
  Wirkung.
- **Seit Notiz 0068** öffnet der Spieler Türen mit `E`, nur Ladentüren gehen vor ihm von
  selbst auf. Der nächste Punkt gilt weiter für Bewohner.
- Türblätter sind **nur Bild**, ohne Kollision (Issue #123). Eine Tür öffnet, wenn
  der Spieler oder ein Bewohner 0,9 m vor ihr ist, schwingt in 0,25 s vom
  Gehenden weg und schließt 2 s nach dem Letzten (Echtzeit). Im Zeitraffer öffnet
  sie um dessen Faktor schneller, das Schließen bleibt gleich. Ladeneingänge haben
  Schiebetüren. Für abgewiesene Bewohner bleibt sie in LOD 0 zu (#158, Notiz 0037).
  Gesperrte Türen gibt es in Läufen mit Spieler; er
  öffnet sie nicht (Notiz 0043). Bewohner haben keine Kollision, man läuft durch sie hindurch.
- Das Fadenkreuz nennt das Möbel bis 2 m vor dem Auge, im Spiel auch, was der Spieler
  damit tun kann (Notiz 0050). Solange er etwas tut, steht er; umsehen geht. Wände und
  Türblätter halten den Blick auf, auch ein offenes Blatt dort, wo es steht. Für
  Namensschilder gilt dasselbe. Seit Notiz 0055 zeigen die Türen Modelle; Türen mit Glas
  halten beides weiter auf.
- **Vorläufig, bis Peter es im Fenster gesehen hat:** Maße und Tempo der Türen,
  Schiebetüren an den Läden, die Zarge und dass Türblätter den Hinweis
  sperren.

**Festgelegt (Peter, 2026-12-22):** An den Treppen stehen Wände (Notiz 0033):
außen, hinten am Podest und zwischen den Läufen. Im Treppenhaus fällt der
Spieler nirgends tiefer als eine Stufe. Vorher fiel er an Treppenloch, Podest
und oberem Lauf bis zu 3 m, ohne Schaden.

## Alternativen

- **Dynamischer oder kinematischer Körper:** Der Löser der Physik verschöbe den
  Spieler zusätzlich, und der Ort hinge an der Reihenfolge der Systeme.
- **Stufenlogik** (anheben, vor, absetzen): unnötig, weil Treppen Rampen sind
  und keine Schwelle über 50 mm liegt.
- **Waagerechtes Tempo auf Rampen:** Jeder Schritt verlöre auf der Treppe
  14,5 % des Tempos.
- **Eine Pose je Frame** statt je Tick: Dann hinge das Protokoll an der
  Bildrate.
- **Unsichtbare Sperre an der Treppenkante:** fühlt sich ohne sichtbares
  Geländer wie ein Fehler an.
- **Geländer statt Wände:** Peter hat sich nach seinem Rundgang für Wände
  entschieden; sie brauchen keine eigene Form und keine eigene Regel.

## Folgen

- Gemessen im Mini-Viertel, ohne Fenster, bei 1:12 (1,5 und 3,0 m/s). Was sich mit
  1:15 ändert, steht in Notiz 0038:
  - Auf allen 7 Treppen bleibt das Tempo auf den Läufen bei 1,50 und 3,00 m/s
    (± 5 mm/s), wenn man in der Mitte geht. Mit gehaltener Taste bis 60° neben
    der Achse und bis 0,3 m neben der Mitte hängt auf 9 120 Wegen keiner, und
    niemand kommt länger als 0,1 s nicht voran. Die zwei Bremsen aus der Zeit
    ohne Treppenwände (Deckenkante im Keller, Kante des oberen Laufs) sind weg.
    Neu sind die 0,1 m breiten Enden der mittleren Wand, am Podest und vorn an
    der Treppe: Wer fast gerade darauf zugeht und die Richtung hält, bleibt
    stehen. Das gilt bis 12° neben der Geraden zum abwärts führenden Lauf hin,
    rennend bis 10°, je nach Zielpunkt einzeln bis 16°. Zur anderen Seite gleitet
    er langsam vorbei. Läuft er schräg über das Podest darauf zu, hält es ihn in
    einzelnen Fällen bis zu 4,4 s auf. Etwas Drehen löst den Halt.
  - Aus rund 2 200 Plätzen in den sieben Treppenhäusern, 336 davon auf den
    Läufen, gegen jede Kante und Wand gelaufen (35 456 Wege): kein Fall tiefer
    als 25 mm, niemand sitzt fest.
  - Alle 60 Öffnungen sind in beide Richtungen frei, auch 30° schräg.
  - Ein Rundgang durch alle 75 Orte (1 340 m) geht gehend und rennend ohne Halt
    und ohne einen Schritt in der Luft.
  - Ein zufälliger Irrlauf über 2 Stunden Gehzeit (vor den Treppenwänden einmal
    26 Stunden) läuft sich nirgends fest und findet kein Loch im Boden.
- **Die Kamera schneidet ab 30 mm.** Das Auge kam unter der Treppe bis auf
  44 mm an eine sichtbare Stufe heran, denn die Stufen ragen unter die Rampe. Das
  reicht bei 16:9; in breiteren Fenstern können die Bildecken noch schneiden.
- **Auf einer Rampe schräg gegen die Wand gedrückt** läuft man schneller, als
  der Anteil des Wunsches entlang der Wand ergäbe: bei 85° zur Wand hin 15 bis
  17 % mehr (vor #195 bis zu 84 %). Das volle Tempo überschreitet man nie. Das
  nehmen wir hin.
- Die Möbel sind Vollblöcke. Auch das **Haltestellendach** ist einer, obwohl
  Bewohner darin stehen (Notiz 0037); der Spieler kommt erst hinein, wenn der
  Kollider zerlegt wird.
- Die Kapsel ist nicht der Agent der Raster-Navigation (Notiz 0036). Dass der
  Spieler überall hinkommt, prüfen die Lauf-Tests, nicht das Raster.
- Der Takt und das Vorspulen der Aufnahmeserie rechnen im Hauptthread. Auf
  einem Arbeitsthread wartete die Simulation auf Threads, die sie selbst belegte;
  mit nur einem Kern standen Spiel und Serie für immer.
- Wird unter einem Stehenden der Boden entfernt, merkt er es erst beim nächsten
  Schritt. Bauen und Abreißen (nach dem MVP) müssen ihn anstoßen.
- Der LOD-Fokus am Spieler steht in Notiz 0040.
- Offen: Peters aufgezeichnete Fahrt und der Rundgang im Fenster. Auf Wayland
  und einer echten Grafikkarte ist noch nichts geprüft.
