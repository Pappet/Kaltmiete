# 0035 – Objekt-Posen und Grundflächen

- **Status:** vorgeschlagen
- **Datum:** 2026-12-21
- **Phase:** 3 (M3, Aufgabe 3.1b, Issue #116)
- **Bezug:** 0010 (Möblierung und Belegung im Viertel-Format), 0020
  (Gebäude- und Content-Validator), 0033 (Graubox-Geometrie), 0034 (Brücke
  und Darstellung); Entwurf M3: F6, F8, E15, E21; Nacharbeit Issue #137,
  Versatz Issue #141 und Mindestabstand Issue #140 (Nachträge am Ende)

## Kontext

Notiz 0010 hat die Pose eines Objekts im Raum auf „mit der Darstellung“
verschoben: Bis M2 kennt ein Objekt nur seinen Ort. Seit 3.1a steht die
Graubox (Notiz 0033), und ab 3.4 sollen Bewohner an einem Slot stehen, ab 3.7
geht der Spieler durch die Räume. Dafür braucht jedes Objekt mit Rechteck
eine Pose, eine Grundfläche und Kollider, und der Validator muss die beiden
Regeln prüfen, die nur mit Geometrie gehen: Regel 5 (Slot begehbar und
erreichbar) und Regel 10 (keine Überlappung mit Möbeln, Wänden, Türöffnungen
und Treppen).

Peter hat F6 entschieden: (a) automatische Platzierung an den Wänden mit
optionaler Pose je Objekt im Content. Ein neues Viertel braucht so keine
Handarbeit (Leitprinzip „neue Viertel ohne neuen Code“, Notiz 0010).

## Entscheidung

### Schema (`city_content`, nur angehängt)

- **Grundfläche je Objekttyp:** `ObjectType.footprint: Option<Footprint {
  width, depth, height, offset }>` in Metern; Breite entlang Objekt-x, Tiefe
  entlang Objekt-z (Vorderseite +Z), Mitte im Ursprung oder um das optionale
  `offset` daneben (Issue #141, zweiter Nachtrag). Die 18 Typen mit Modell haben
  als Grundfläche Maße aus der Sculta-Quelle (Issue #137, siehe Nachtrag;
  umgesetzt als Hüllquader des ganzen Modells, auf cm gerundet); die drei
  ohne Modell (`outside_workplace`,
  `craft_bench`, `queue`) keine. Sie sind Punktobjekte ohne Quader und
  Kollider. Ladeprüfung: endlich, Breite und Tiefe größer als 0,1 m (Issue
  #140) und bis 10 m, Höhe größer 0 und bis 2,8 m; ohne Angabe ist die Höhe 1,0 m
  (`DEFAULT_FOOTPRINT_HEIGHT_METERS`).
  - **Abweichung von #116:** Statt einer Standardtabelle je Objekt-Tag steht
    die Grundfläche am Typ. Sieben Typen haben keinen Tag (Sofa, Fernseher,
    beide Theken, Backofen, Personaltisch, Haltestelle), Wasserhahn und
    Dusche haben zwei; eine Tag-Tabelle trägt deshalb nicht.
  - Bis #137 standen dort teils Schätzwerte (Toilette 0,4 × 0,7 × 0,8 m statt
    0,40 × 0,58 × 0,84 m aus der Quelle). Seit #137 gilt die Quelle für alle
    Typen.
- **Pose je Objekt:** `PlacedObjectDef.pose: Option<PoseDef { x, y, rot }>`.
  Im RON in Metern wie die Portalpositionen, intern ganze mm (damit `Eq`
  bleibt und Vergleiche ohne Gleitkomma-Rauschen gehen); NaN, ∞ und Beträge
  über der Portal-Grenze lehnt das Laden ab. `rot` in Grad, nur 0, 90, 180,
  270, gegen den Uhrzeigersinn von oben wie `PlayerPose.yaw`; bei 0 zeigt die
  Vorderseite nach Süden. Die Pose ist der **Objektursprung** (dort sitzt das
  Modell, dort hängen die Slots), nicht die Mitte der Grundfläche. Eine Pose
  nur in Räumen und Außenzonen, ihr Ursprung im Rechteck des Orts. Ob die ganze Grundfläche passt, prüft
  erst Regel 10.
- **Regel 10** ist die neue Variante `Rule::Placement` am Ende des Enums.
  Ihre Befunde sortieren deshalb hinter Regel 12; das ist gewollt (nur
  anhängen).

### Automatik (`city_graybox::placement`)

`furnish(def, layout, objects, graybox)` gibt je Objekt mit Rechteck genau
eine Pose. Je Ort, Objekte nach Schlüssel, alles in ganzen mm:

1. **Posen aus dem Content** zuerst und ungeprüft. Sie zählen danach als
   belegt; kollidiert eine, meldet das Regel 10.
2. **Wände:** Rücken bündig an die Innenfläche (Rechteck um die halbe
   Wandstärke von 0,1 m verkleinert). Zuerst die Wand mit der **kleinsten
   belegten Länge**, bei Gleichstand N, O, S, W; entlang der Wand im
   Uhrzeigersinn in 0,1-m-Schritten.
3. **Frei:** alle Drehungen, zeilenweise ab Nordwest im 0,5-m-Raster.
   Punktobjekte (Warteschlange) kennen nur diesen Durchgang.
4. Ein Kandidat gilt, wenn die Grundfläche in der Innenfläche liegt, keine
   Türvorzone und keine Treppenzone schneidet, zu anderen Grundflächen 0,1 m
   Abstand hält, kein fremdes Freiquadrat (0,6 × 0,6 m vor einem Slot)
   schneidet, die eigenen Freiquadrate frei bleiben und kein fremdes
   schneiden (Issue #140) und er **kein neues Erreichbarkeitsproblem**
   schafft (Issue #137): Seine Slots sind von jedem Portal aus erreichbar,
   und was vorher erreichbar war, bleibt es. Ohne vorbestehendes Problem
   heißt das wie bisher: danach ist **jeder Slot des Orts von jedem Portal
   aus erreichbar**. Regel 5 ist also schon in die Platzierung eingebaut.
5. **Rückfall:** ohne gültigen Kandidaten die Mitte der Innenfläche mit rot 0
   und ein Befund (Regel 10). Jedes Objekt mit Rechteck hat damit eine Pose.

Einzelheiten:

- **Außenzonen** haben keine Wände. Als Wand gelten nur **freie Kanten**,
  an denen kein Raum und keine andere Außenzone desselben Stockwerks
  anliegt; nur an Kanten zu einem Raum schrumpft die Innenfläche um 0,1 m.
  So stehen die drei Haltestellen an der Südkante von `tram_stop`, Rücken
  zum Gelände, Wartende mit Blick auf die Straße.
- **Treppenzone:** Treppe, Antritt bzw. Austritt (1,2 m vor dem Ende) und
  der Durchgang daneben, im unteren und im oberen Raum. Sie sperrt **Möbel,
  nicht Personen**: Die Breitensuche sperrt nur die Treppengrundfläche
  (unten die Läufe, oben das Loch), denn Antritt, Austritt und Durchgang
  sind Wege.
- **Zugangspunkte:** Ein Slot neben dem Objekt ist über seinen Punkt
  zugänglich (zu nah an der Grundfläche: auf Fläche + 0,35 m geschoben). Ein
  Slot **auf** dem Objekt (Bett, Dusche, Sofa, Haltestelle) hat drei
  Kandidaten, vorn, links und rechts; einer reicht (Projektplan Regel 5:
  „freier Zugang von mindestens einer Seite“). In `mini` wäre das mit der
  Verteilung nicht nötig, es macht die Automatik für neue Viertel aber
  robuster (in der Reihe ab Nordwest passte das vierte Bett der
  Bäckerwohnung nur so).
- **Portal-Zugangspunkte:** Mitte der Öffnung 0,45 m im Ort, bei Treppen
  0,45 m vor dem Antritt bzw. Austritt. Der Treppenpunkt zählt immer, auch
  wenn er bei einer Treppe bündig an der Stirnwand hinter der Wand läge;
  dann ist er nicht begehbar, und Regel 5 meldet das Portal, sobald der Ort
  Objekte mit Slots hat. Tram-Portale und Portale ohne Position haben
  keinen.
- **Slot-Lage:** Drehung per Tabelle (kein `sin`/`cos`), Blickrichtung
  ganzzahlig in Hundertstel Grad: `yaw = rot + facing + 180°`, dieselbe
  Regel wie `slot_facing_to_yaw`. Der Slot-Punkt liegt auf der
  Bodenoberkante plus Offset.
- Objekte mit unbekanntem Typ, Typen mit ungültiger Grundfläche und
  Objekte mit ungültiger Pose (Drehung, Ursprung) werden übersprungen;
  Regel 6 bzw. die Ladeprüfung melden sie schon, platziert ergäben sie nur
  Folgebefunde.

**Warum die kleinste Belegung zuerst?** „Uhrzeigersinn ab Nordwest“ allein,
wie im Entwurf, stellt fast alles an die Nordwand (im Nachbau vor #115 168
von 186 Objekten); im Wohnzimmer stünden Wasserhahn, Kühlschrank, Heizkörper, Sofa,
Herd und Fernseher in einer Reihe. Verteilt ergibt `mini` N 67, O 62, S 30,
W 21 (seit den Maßen aus #137: N 68, O 62, S 29, W 21; mit dem Versatz aus
#141: N 67, O 62, S 30, W 21; mit dem Mindestabstand aus #140: N 68, O 62,
S 30, W 20). Beide Varianten sind
gültig; die Regel ist gleich einfach und gleich deterministisch.

**Ergebnis für `mini`:** 201 Objekte, 188 mit Pose (8 aus dem Content, 180
automatisch), 13 an abstrakten Orten ohne Pose (Außenwelt, Werkbank), kein
Rückfall, kein Befund. Ohne eine einzige Pose ist `mini` ebenso gültig. Die
8 Posen stehen in den Läden (Peters Entscheidung zum Ladenaufbau): Theken als
Reihe vor der Rückwand mit dem Personal dahinter, Kundschaft von der
Straßenseite, die Schlange quer durch den Laden, die Brotregale an der
Westwand. Erwartet waren 10–20 Posen; es wird nichts aufgefüllt.

### Regeln 5 und 10 in `city_graybox` (E21)

**Abweichung von Notiz 0020:** Die Regeln 5 und 10 stehen nicht im Validator
von `city_content`, sondern in `city_graybox::validate`, denn sie brauchen
Treppen, Öffnungen und Posen, und `city_content → city_graybox` wäre ein
Zyklus. Die Befunde nutzen den `Finding`-Typ von `city_content`;
`city_headless --validate` meldet beide Listen zusammen, sortiert nach
(Regel, Bereich, ID, Meldung). CI prüft damit ab jetzt auch die Geometrie.

- Regel 5 unter der vorhandenen Variante `Rule::Slots` (keine zweite
  Variante mit derselben Nummer): Jeder Slot ist begehbar und von jedem
  Portal seines Orts erreichbar. Raster 0,1 m und Radius 0,3 m aus
  `city_nav::NavSettings`, damit Validator und Navigation (3.2) sich nicht
  widersprechen; das Quadrat statt des Kreises ist etwas strenger.
- Regel 10 als `Rule::Placement`: Grundfläche außerhalb der Innenfläche, in
  einer Türvorzone (0,8 m ab Wandfläche frei) oder Treppenzone,
  Überlappungen, Freiquadrat in einer fremden Grundfläche, einer Türvorzone,
  (seit #137) einer Treppenzone oder (seit #140) einem Freiquadrat eines
  anderen Objekts, Rückfall-Pose: Fehler. Typ mit Modell
  ohne Grundfläche: Warnung, das Objekt wird als Punkt platziert. Ein
  Freiquadrat außerhalb der Innenfläche hat keinen eigenen Befund; sein
  Zugangspunkt ist dann nie begehbar, und Regel 5 meldet den Slot. Das gilt,
  solange das Freiquadrat so groß ist wie das Quadrat der Begehbarkeit und
  jede Innenfläche ein Vielfaches der Rasterzelle misst; ein Test in
  `placement.rs` sichert beides ab.
- Die Befunde der Graubox selbst werden Regel 2 (Portale, Treppen) bzw.
  Regel 10 (Öffnung an der Ecke, Treppendurchgang, Treppe vor einer Tür).
  **Eine Tür oder ein Durchgang ohne Position ist ein Fehler** (Regel 2,
  Peters Entscheidung): Ohne Öffnung ist der Raum in 3D geschlossen.
- Hat ein Viertel Graubox-Befunde, läuft die Platzierung dort nicht; auf
  einem kaputten Grundriss entstünden nur Folgebefunde. Die Kehrseite: Eine
  Tür ohne Position verdeckt die Möbel-Befunde des Viertels, bis sie
  behoben ist.
- Auch wenn alle Objekte eines Orts in den Rückfall fallen, prüft Regel 5
  die Portale des Orts. So nennt der Befund die Ursache (etwa einen
  gesperrten Treppenantritt) und nicht nur „kein gültiger Platz“. Seit #137
  fallen die übrigen Objekte dort gar nicht mehr in den Rückfall, solange
  sie kein neues Problem schaffen: Gemeldet wird nur der Verursacher.

### Nicht im Hash (E15)

Posen und Grundflächen sind statischer Content wie die Rechtecke.
`state_hash` hasht nur Laufzeit-Zustand, und `city_sim` liest beides bis 3.4
nicht. Zustands-Hash und Tagesablauf-Snapshots bleiben gleich (geprüft).
Ab 3.4 gehen die Slots als `NavGeometry` in die Simulation; die ganzzahligen
`point_mm` und `yaw_cdeg` sind dafür schon die passende Form. Werden Möbel in
M5 beweglich, wandert die Pose in den Zustand und dann in den Hash.

### Kollider

`city_graybox::colliders` beschreibt die Kollider ohne Physik-Engine, in
ganzen mm; `city_physics` baut daraus Avian-Kollider, `city_view` legt je
(Gebäude, Stockwerk) einen statischen Körper mit Verbund-Kollider an.

- Böden, Decken, Wände (auch die um Treppen, Notiz 0033), Füller, Dächer und
  Podeste: je Box ein Quader. Wände sind an den Öffnungen unterbrochen, **die
  Kollider bleiben an Türen offen** (F8); Türblätter sind nur Bild (Notiz 0041).
  Ist eine Tür für den Spieler gesperrt, steht dort eine eigene Fläche außerhalb
  dieser Beschreibung (Notiz 0043).
- **Rampen statt Stufen:** je Treppenlauf eine schräge Platte von Wand zu Wand
  (Lauf 1 1,2 m, im Keller 1,1 m, Lauf 2 1,0 m) und 0,2 m Dicke, deren
  Oberkante durch die Vorderkanten der Stufen läuft (31,2°). Lauf 1 beginnt eine Auftrittstiefe vor der Treppe auf dem
  Boden und endet auf dem Podest, Lauf 2 beginnt auf dem Podest und endet
  bündig an der Lochkante. Ob der Controller (3.7) das hinaufkommt, ist
  offen; die Stufen-Boxen bleiben in der Beschreibung, eine Alternative mit
  Stufen-Kollidern und Schritthöhe ist also möglich.
- Möbel: je Quader ein Kollider; die Beschreibung (`ColliderDesc.object`)
  trägt den Objekt-Schlüssel. Punktobjekte haben keinen.
- `city_view` bündelt alle Teile eines (Gebäude, Stockwerk, Schicht) in
  einen Verbund-Kollider; Schichten sind Gebäude (mit Rampen), Decken und
  Dächer (`ColliderKind::Cover`, seit #137) und Möbel. Ein Strahl liefert dann
  nur diesen Körper, nicht das getroffene Möbel. Das Möbel für den Hinweis im
  Fadenkreuz nennt der Treffpunkt: `Furnishing::box_at` sucht den nächsten
  Quader, höchstens 5 mm entfernt (Issue #123). Eigene Kind-Kollider je Möbel
  braucht es dafür nicht.
- `mini`: 646 Kollider (361 Gebäude, 85 Decken und Dächer, 14 Rampen,
  186 Möbel).

### Darstellung

`city_view` zeigt die Möbel als Quader je (Gebäude, Stockwerk, Möbelart) mit
einer dunklen Leiste oben an der Vorderseite, damit die Drehung im Bild
prüfbar ist, dazu Slot-Marker mit Nase in Blickrichtung (Taste `N`,
`--slots`), Beschriftungen bis 15 m (Taste `L`) und die Kollider als
Drahtgitter (Taste `G`, `--kollider`). Möbel verdecken keine Beschriftungen;
eine Möbel-Beschriftung, die eine nähere oder die eines Bewohners
überdecken würde, entfällt. Die Drahtgitter folgen dem Stockwerk-Schnitt,
die von Decken und Dächern zusätzlich der Taste `C`, die der Möbel der
Taste `M` (#137). Punktobjekte ohne Quader (Warteschlange) sind
nur zusammen mit den Slot-Markern beschriftet.

## Alternativen

- **Alle Posen von Hand in `mini.ron`** (F6 b): 188 Einträge (201 Objekte,
  13 davon an abstrakten Orten), und jedes neue Viertel wieder Handarbeit.
- **Möbel-Vorlagen je Raumart** (F6 c): passt zu den Innenraum-Varianten des
  Projektplans, lohnt sich aber erst mit mehr Grundrissen.
- **Grundfläche je Tag** (#116): trägt nicht, siehe oben.
- **Pose als `f32`**: verliert `Eq` und bringt Rundungsrauschen in Vergleiche
  und Snapshots.
- **Regeln 5 und 10 in `city_content`** (Notiz 0020): ohne Geometrie nicht
  prüfbar, und die Geometrie in `city_content` hieße, `city_graybox` dorthin
  zu verschieben.
- **Stufen-Kollider:** genauer, aber ohne Schritthöhe im Controller nicht
  begehbar; die Rampe ist für 3.7 der einfachere Anfang.

## Folgen

- Kapseln stehen bis 3.4 auf ihren Standpunkten aus 3.3 (Mittelpunkt
  ±1,5 m) und damit sichtbar auch in Betten und Duschen. Erst 3.4 setzt sie
  an den Slot.
- Content-Änderungen, die Regel 5 oder 10 verletzen, machen CI rot; die
  Meldung nennt Objekt, Slot und Portal. Fremde Content-Stände mit Türen
  ohne Position werden rot.
- Eine gesperrte Tür löst seit #137 keine Kaskade mehr aus: Validator und
  Automatik melden nur den Verursacher (Nachtrag). Offen bleibt die Kaskade
  in einem Ort, den Content-Posen teilen, ohne ein Portal zu sperren
  (Nachtrag, Umsetzung Punkt 2; offene Frage an Peter).
- Snapshots in `city_graybox`: `mini_placements` (eine Zeile je Pose) und
  `mini_colliders` (Zähler und die 14 Rampen); `mini_boxes` aus 3.1a bleibt
  unverändert, weil die Möbel eine eigene Liste sind. Ändert sich ein
  Grundriss, ändern sich die Posen der Automatik in diesem Ort mit.
- Die Maße sind seit #137 an den mit Sculta 0.4.7 gebauten GLBs gemessen
  (Hüllquader aller Knoten). Ändert sich eine Quelle, ist die Grundfläche
  neu abzulesen.

## Nachtrag: Issue #137 (Festgelegt Peter 2026-12-21)

Festgelegt hat Peter:

1. **Grundflächen nach den Quellen, alle Typen werden geprüft.** Seine
   Werte: Toilette 0,40 × 0,58 × 0,84, Bäckertheke 2,04 × 0,88,
   Kiosk-Theke 0,91 tief (asymmetrisch, Mitte prüfen), Haltestellendach
   3,35 × 1,63 × 2,49, Wasserhahn 1,05 hoch.
2. **Validator und Automatik melden nur den Verursacher.** Ein Kandidat
   gilt, wenn er kein neues Erreichbarkeitsproblem schafft.
3. **Backöfen bleiben bei der Automatik** (nur Optik; eine Pose erst mit
   echten Modellen).

### Umsetzung (offene Fragen an Peter sind gekennzeichnet)

1. **Maße.** Umgesetzt für die übrigen Typen als Hüllquader des ganzen
   Modells (mit Griffen, Überständen und Aufbauten), auf cm gerundet. Für
   Breite, Tiefe und Lage ist das **festgelegt (Peter, 2026-12-22, Issue
   #141):** „Die Werte stammen aus den gemessenen Hüllquadern der GLBs“. Die
   Höhen nennt das Issue nicht; dort bleibt der Hüllquader eine Lesart und
   eine offene Frage an Peter (Kiosk-Theke 1,37 bis zur Kundenanzeige, Bett
   0,92 bis zum Kopfteil). An zwei Stellen gilt statt dessen Peters Zahl, in
   #141 bestätigt: Wasserhahn 1,05 (Hals; der Auslaufbogen reicht bis
   1,115) und Haltestelle nur das Dach (ohne das Schild darauf bis 3,00;
   bis Notiz 0055 stand es an einem Mast daneben).
   Gemessen an den GLBs (Sculta 0.4.7), gegengerechnet an den Skripten:

   | Typ | vorher | nach der Quelle (B × T × H, m) | Bemerkung |
   | --- | --- | --- | --- |
   | `bed` | 1,2 × 2,1 × 0,55 | 1,16 × 2,03 × 0,92 | Höhe = Kopfteil |
   | `toilet` | 0,4 × 0,7 × 0,8 | 0,40 × 0,58 × 0,84 | Mitte z +0,01 |
   | `shower` | 0,9 × 0,9 × 2,1 | 0,90 × 0,90 × 2,13 | Brausearm |
   | `stove` | 0,6 × 0,6 × 0,9 | 0,60 × 0,66 × 0,91 | Griffstange vorn, Mitte z +0,028 |
   | `faucet` | 0,65 × 0,5 × 0,9 | 0,64 × 0,49 × 1,05 | Höhe nach Peter (Hals); Auslaufbogen bis 1,115 |
   | `radiator` | 1,0 × 0,25 × 0,75 | 1,06 × 0,14 × 0,72 | Ventile, Mitte x +0,056; kein Wandabstand |
   | `sofa` | 1,85 × 0,9 × 0,85 | 1,84 × 0,82 × 0,80 | Mitte z −0,01 |
   | `tv` | 1,2 × 0,45 × 1,15 | 1,18 × 0,45 × 1,13 | Mitte z +0,015 |
   | `bakery_counter` | 2,0 × 0,85 × 1,25 | 2,04 × 0,88 × 1,26 | Arbeitsplatte |
   | `bakery_oven` | 1,5 × 0,95 × 2,0 | 1,52 × 1,12 × 2,17 | Haube vorn über, Mitte z +0,09 |
   | `kiosk_counter` | 1,8 × 0,8 × 0,95 | 1,84 × 0,91 × 1,37 | Vorbauregal, Mitte z +0,0435; Höhe = Kundenanzeige der Kasse |
   | `tram_stop` | 3,1 × 1,5 × 2,4 | 3,35 × 1,63 × 2,49 | Dach; das Schild darauf nicht |
   | `bakery_display` | 1,2 × 0,5 × 1,95 | 1,24 × 0,52 × 1,96 | Kranz, Mitte z +0,011 |
   | `kiosk_display` | 1,25 × 0,45 × 1,55 | 1,24 × 0,44 × 1,56 | |
   | `standing_table`, `staff_table` | 0,75 × 0,75 × 1,1 | 0,72 × 0,72 × 1,08 | |
   | `food_bank_counter` | 2,4 × 0,8 × 0,9 | 2,41 × 0,80 × 0,90 | |
   | `fridge` | 0,6 × 0,65 × 1,75 | 0,60 × 0,65 × 1,74 | Griffe, Mitte z +0,026 |

   Bis #141 blieb die Grundfläche auch bei asymmetrischen Modellen mittig;
   seitdem trägt `offset` den Versatz (zweiter Nachtrag). Im Content
   rücken die Brotregale auf x 0,36 (Rücken bündig); die übrigen sechs
   Laden-Posen bleiben und sind gültig. Der Kiosk-Heizkörper stand mit #137
   an der Westwand; seit #141 steht er wieder an der Südwand (zweiter
   Nachtrag).
2. **Nur der Verursacher.** Verglichen werden die
   Probleme vor und nach dem Kandidaten als Menge (Portal nicht begehbar,
   Slot nicht begehbar, Slot von Portal k nicht erreichbar, Slot nur von
   verschiedenen Zugangspunkten aus erreichbar). Ein Herd in der Wohnungstür
   ergibt so genau Regel 10 (Pose) und Regel 5 (Portal) statt sieben Fehlern.
   Das löst die Kaskade nur für gesperrte Portale. Zwei Fälle bleiben, beide
   offene Fragen an Peter:
   - **Geteilter Ort.** Teilen Content-Posen einen Ort, ohne ein Portal zu
     sperren, gilt ein Kandidat nur, wenn seine Slots von allen begehbaren
     Portalen aus erreichbar sind. Liegen alle Portale auf einer Seite,
     findet die Automatik dort Platz. Liegen Portale auf beiden Seiten, ist
     kein neuer Slot von allen aus erreichbar: Jedes Objekt ohne Pose fällt in
     den Rückfall und bekommt einen eigenen Befund „kein gültiger Platz“,
     auch wenn auf beiden Seiten Platz wäre.
   - **Kein Portal begehbar.** Ist kein Portal des Orts begehbar, gilt
     jeder begehbare Slot als erreichbar. Die Prüfung meldet dann nur das
     Portal; ein Slot, den andere Grundflächen einschließen, wird erst
     gemeldet, wenn das Portal wieder frei ist (schon seit 3.1b so). Die
     Automatik verlangt dort seit #137 von einem Kandidaten nur, dass alle
     Slots begehbar bleiben; die Erreichbarkeit prüft sie nicht (vorher fiel
     jedes Objekt ohne Pose in den Rückfall).

   Freiquadrate verschiedener Objekte durften sich bis #140 überlappen;
   seitdem gilt ein Mindestabstand (dritter Nachtrag).

Technisch mitgenommen: Freiquadrat in einer Treppenzone ist ein Befund zu
Regel 10 (wie in der Automatik); Tasten `C` und `M` blenden auch die
Kollider-Drahtgitter von Decken, Dächern und Möbeln aus.

## Nachtrag: Issue #141, Versatz der Grundfläche

**Festgelegt (Peter, 2026-12-22):** `ObjectType.footprint` bekommt ein
optionales Versatz-Feld. Ohne Angabe bleibt die Grundfläche im Ursprung
zentriert; die Modelle bleiben unverändert.

- **Schema:** `Footprint.offset: (x, z)` in Metern, Standard `(0, 0)`: Lage der
  Mitte der Grundfläche gegen den Objektursprung, in Objektkoordinaten.
  Ladeprüfung: endlich, je Achse kleiner als die halbe Seite (in ganzen mm),
  der Ursprung liegt also immer echt in der Grundfläche. Das ist eine
  technische Schranke, keine Entscheidung von Peter: Am Ursprung hängt, auf welcher Seite der Zugang eines Slots liegt.
- **Pose und Slots hängen am Ursprung** und bleiben dort: Der Slot-Punkt ist
  Ursprung plus gedrehter Slot-Offset, unabhängig vom Versatz. Die
  **Zugangspunkte** hängen dagegen an der Kante der Grundfläche (Fläche +
  0,35 m, vorn, hinten, links und rechts) und wandern mit ihr.
- **Eine Funktion:** Maße, Versatz und Drehung verrechnet nur
  `Shape::rotated` in `city_graybox::placement`. Wand- und freie Kandidaten
  legen die Nordwestecke der gedrehten Grundfläche fest und rechnen daraus den
  Ursprung zurück; der Rücken bleibt so bündig. Quader, Kollider, Prüfung,
  Nav-Eingabe und Ansicht lesen alle `Placement.footprint`. Die Beschriftung
  in `city_view` sitzt über der Mitte des Quaders.
- **Werte:** Mitte des gemessenen Hüllquaders, auf mm gerundet: Backofen
  z +0,090, Heizkörper x +0,056, Kiosk-Theke z +0,044, Herd z +0,028,
  Kühlschrank z +0,026, Fernseher z +0,015, Brotregal z +0,011, Toilette
  z +0,010, Sofa z −0,010, Wasserhahn z +0,007. Das Issue nennt die ersten
  fünf; die übrigen fünf ragten 8 bis 15 mm hinaus, mehr als die Rundung, und
  haben deshalb auch einen Versatz (Lesart der Abnahme). Jetzt ragt kein Modell
  weiter als 3 mm hinaus (Test `footprints_match_the_model_hulls`). Haltestelle
  (nur Dach) und Wasserhahn (Hals) bleiben wie oben.
- **Wirkung in `mini`:** Bei 112 Objekten bleibt die Grundfläche, wo sie war,
  und der Ursprung rückt um den Versatz. Herd, Kühlschrank und Wasserhahn: Ihr
  Slot liegt jetzt 1 bis 8 mm näher als 0,35 m vor der Grundfläche, der
  Zugangspunkt rückt um so viel vor. Wo der Slot schon vorher zu nah lag,
  ändert sich der Abstand vom Slot zum Zugangspunkt: Kiosk-Theke Kunde
  105 → 149 mm, Personal 105 → 61 mm, Backofen 110 → 200 mm, Toilette
  140 → 150 mm, Sofa 460 → 450 mm (wichtig für das Endstück in 3.4). Der
  Kiosk-Heizkörper wechselt von der West- an die Südwand (zwischen Theke 1 und
  Lagertür), weil sein Slot 5,6 cm neben der Mitte der Grundfläche liegt. Die Brotregale stehen auf
  x 0,35 (Modellrücken bündig).

## Nachtrag: Issue #140, Mindestabstand und Mindestbreite

**Festgelegt (Peter, 2026-12-22):** Zugangspunkte verschiedener Objekte halten
0,6 m Mindestabstand: Ihre Freiquadrate im selben Raum überlappen nicht. Der
Validator meldet Verstöße, die Automatik meidet solche Plätze. Der
Kunden-Stehtisch steht nicht im Personalgang des Kiosks. Jede
Grundflächenseite ist größer als 0,1 m.

- **Regel:** Verglichen werden nur Freiquadrate **verschiedener** Objekte
  desselben Orts, Berührung an der Kante ist erlaubt. Zwei Zugangspunkte liegen
  damit auf mindestens einer Achse 0,6 m auseinander. Verstöße sind Fehler zu
  Regel 10 (`PlacementFinding::ClearanceOverlap`), ein Befund je Slot-Paar,
  auch wenn zugleich die Grundflächen überlappen.
- **Warteplätze** (w1–w6) haben je ein Freiquadrat und zählen gegen andere
  Objekte, nicht gegeneinander. In `mini` reicht der Platz: Am engsten ist es
  zwischen Brotregal 2 und w6 der Bäckerei (50 mm Luft) und zwischen
  Kiosk-Stehtisch 1 und w1 (60 mm).
- **Slots auf dem Objekt** (Bett, Dusche, Sofa, Haltestelle) haben kein
  Freiquadrat, weil einer von drei Zugängen reicht. Für sie gilt die Regel
  nicht; ein Zugangspunkt vor dem Sofa darf also näher als 0,6 m an einem
  anderen liegen (naheliegende Lesart von „Freiquadrate“, offene Frage an
  Peter).
- **`mini` bleibt lösbar**, mit und ohne Content-Posen: kein Rückfall, kein
  Befund. Es brauchte keine neue Content-Pose. Beide Kiosk-Stehtische
  stehen jetzt vor den Theken (West- und Nordwand); ein Test hält fest, dass
  dort hinter den Theken kein Kundenplatz liegt. Die Automatik selbst kennt
  keinen Personalgang.
- **Kiosk-Heizkörper:** Er steht seit #141 an der Südwand zwischen Theke 1 und
  Lagertür, also am Personalgang (0,75 m zwischen Heizkörper und Thekenflucht).
  Sein Freiquadrat ist frei, beide Personalplätze sind erreichbar.
- **Mindestbreite:** Eine Seite bis 0,1 m kann zwischen zwei Zellmitten des
  Nav-Rasters liegen; das Möbel verschwände dort (Notiz 0036). Die Ladeprüfung
  (Schema) lehnt solche Grundflächen ab, gerechnet in ganzen mm: ab 101 mm ist
  eine Seite gültig (`MIN_FOOTPRINT_SIDE_MM`).
