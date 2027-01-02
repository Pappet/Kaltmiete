# 0075 – Kulisse: Props ohne Funktion

- **Status:** vorgeschlagen, drei Punkte festgelegt (Kleinkram, Zäune, Ränder), die übrigen vorläufig
- **Datum:** 2026-12-31
- **Phase:** 4 (Issue #270)
- **Ergänzt durch:** 0083 (Vorlagen je Raumart)
- **Berührt:** 0033 (Graubox), 0035 (Posen und Grundflächen), 0036 (Navigation),
  0051 (Speichern), 0055 (Möbelmodelle), 0068 (Lichtschalter)

## Kontext

`city_view` zeigt nur Modelle von Objekttypen, Türblätter und den Karton. Hängeschrank,
Kochtopf oder Fußmatte haben keine Funktion und deshalb keinen Weg ins Viertel. Fünf Issues
(#273 bis #277) sollen damit Räume einrichten, möglichst gleichzeitig.

## Entscheidung

**1. Eine eigene Liste neben den Objekten** (vorläufig, Frage 1). Kulisse ist kein Objekt der
Simulation: keine Slots, keine Interaktionen, kein Verschleiß, nichts in Zustand, Hash oder
Speicherstand. `city_sim` kennt sie nicht.

**2. Eine Datei je Raumgruppe.** Gelesen werden alle `*.ron` unter `content/decor/<viertel>/`.
Der Dateiname ist frei, es gibt keine Liste der Dateien. Wer Räume einrichtet, legt eine eigene
Datei an und ändert sonst nichts:

| Datei | Wer |
| --- | --- |
| `content/decor/mini/<einheit>.ron` oder `<raumgruppe>.ron`, etwa `a_flat_2.ron`, `treppenhaeuser.ron` | eine Sitzung |
| `content/decor/props.ron` | erzeugt, nur ändern, wenn sich ein Modell ändert |

Kein Rust, keine gemeinsame Datei. Zwei Dateien dürfen denselben Raum füllen; was sich dabei
überlappt, meldet der Validator nach dem Zusammenführen. Auch kein Snapshot zählt Kulisse mit,
damit sich dort nichts in die Quere kommt.

**3. Ein Katalog mit Maßen.** Validator und Navigation brauchen Maße, die GLBs liegen aber
nicht im Repository. `scripts/measure-props.py` misst Hüllquader und Dreiecke aller gebauten
Props (217) und schreibt `content/decor/props.ron`. Ein Eintrag nennt nur noch die ID. Weicht
ein gelesenes Modell mehr als 1 cm ab, meldet es der Start.

**4. Fünf Arten von Einträgen.** Maße in Metern, Drehung wie bei `PoseDef`.

| Eintrag | Lage | Drehung | im Weg |
| --- | --- | --- | --- |
| `OnObject` | Möbel und Punkt in dessen Koordinaten | jedes Grad | nie |
| `OnWall` | Raum, Himmelsrichtung der Wand, Mitte entlang der Wand, Unterkante | von der Wand | siehe unten |
| `OnCeiling` | Raum und Punkt, Oberkante an der Decke | 90°-Schritte | siehe unten |
| `OnFloor` | Raum und Punkt, bis 0,3 m hoch | jedes Grad | nie (festgelegt, Frage 2) |
| `Standing` | Raum und Punkt | 90°-Schritte | immer |

An Wand und Decke ist im Weg, was unter 2,0 m beginnt und je Seite mehr als 0,1 m misst. Was
im Weg ist, hat einen Kollider und sperrt die Navigation wie ein Möbel. Seine Maße entstehen in
ganzen mm ohne Winkelfunktionen.

**5. Erst die Möbel, dann die Kulisse.** `furnish` bleibt unverändert, `decorate` läuft danach
und liest nur. Auch die Lichtschalter stehen vorher fest. Posen ändern sich nie.

**6. Befunde.** Unbekanntes Prop, Möbel, Ort oder Viertel und ungültige Werte meldet
`city_content` (Regel 7 und Schema). Platz und Wege meldet `city_graybox`, mit Datei und Stelle:

- Regel 10: Überlappung mit Möbeln, Kulisse, Wand oder Treppe; außerhalb des Raums; in der
  Vorzone einer Tür oder Treppe; im Freiquadrat eines Slots; an der Wand ohne Wand dahinter, vor
  einem Fenster; vor einem Lichtschalter.
- Regel 5: Ein Slot oder Portal ist nicht mehr erreichbar. Verglichen wird mit dem Stand ohne
  Kulisse, auch in Räumen ohne Slots. Gemeldet wird das Stück, mit dem es eng wird.

Gemeldet wird nur der Verursacher (Notiz 0035): Hat ein Möbel einen eigenen Befund, schweigt die
Kulisse zu allem, was daraus folgt.

Flaches bis 3 cm (Fußmatte, Teppich) darf überall auf dem Boden liegen, auch vor Türen und
unter Möbeln.

**7. Bild wie bei den Möbeln** (Notiz 0055), im Modul `models/decor.rs`: zusammengeführt je
Gebäude, Stockwerk und Oberfläche, Raumlicht, grobe Schatten, Schnitt und Taste `M`. Ohne GLB
oder mit `--kaesten` fehlt ein Prop; nur was im Weg ist, wird ein Kasten. `--messen` nennt
Stücke, Props und Dreiecke; fehlt ein Prop, zählt die Messung nicht für das Gate.

## Alternativen

- **Objekttypen ohne Interaktion:** Sie stünden in Zustand, Speicherstand und Objektsuche, und
  die Automatik könnte ihretwegen Möbel verschieben.
- **Kulisse in `mini.ron`:** Alle Räume lägen in einer Datei, gleichzeitige Arbeit gäbe
  Konflikte.
- **Maße je Eintrag oder je Datei:** Jede Sitzung müsste messen, und dieselben Maße stünden
  mehrfach da.
- **Unter `assets/` wie das Schichtmaterial** (Notiz 0069): Frei Stehendes ändert die Wege. Es
  gehört in die Prüfsumme.

## Folgen

- Die Prüfsumme des Contents ändert sich. Ältere Spielstände laden weiter, mit dem üblichen
  Hinweis; ältere Aufnahmen gelten als „anderer Content“.
- Mit der Probe in der Bruchbude bleiben Hashes und Snapshots gleich, auch mit Navigation.
  Sobald dort oder anderswo ein Körper in LOD 0 um etwas herumgehen muss, können sie sich ändern.
- Kosten der Probe, gezählt im ganzen `mini`:

| | ohne | mit Kulisse |
| --- | ---: | ---: |
| Dreiecke (Möbel und Kulisse) | 212 026 | 218 326 |
| dazu je Stufe der Schattenkarte, höchstens | 63 344 | 64 102 |
| Meshes | 468 | 486 |
| Materialien | 137 | 153 |
| Zeichenaufrufe in der Bruchbude: deckend / Schatten / durchsichtig | 40 / 637 / 3 | 40 / 637 / 3 |
| Zeichenaufrufe in der Übersicht: deckend / Schatten / durchsichtig | 279 / 606 / 36 | 279 / 606 / 37 |

  Gezählt in Bevys Renderphasen unter Lavapipe, 12:00 Uhr. Deckendes fasst Bevy zusammen;
  Durchsichtiges zeichnet es einzeln, hier den Glasdeckel des Topfs. Glas also sparsam aufstellen.
  Die Bildrate auf einer Grafikkarte ist nicht gemessen.
- `coat_rack` ist vereinfacht: 2 248 statt 7 016 Dreiecke. Die drei anderen schweren Props aus
  #269 sind unverändert; das gehört zu den Issues, die sie aufstellen.
- Kulisse altert nicht. Mit dem Schichtmaterial auf Möbeln (#282) bleibt sie sauber, bis auch
  sie einen Zustand bekommt.
- Offen: Ob ein Prop auf einem Möbel wirklich aufliegt, prüft niemand; der Validator kennt nur
  Hüllquader. Neue Räume deshalb im Bild ansehen.

## Fragen an Peter

1. **Eigene Liste statt Objekttypen ohne Interaktion?** Vorläufig ja.
2. **Festgelegt (Peter, 2026-12-31):** Durch kleine Sachen am Boden bis 0,3 m Höhe läuft man
   hindurch. Sonst bleibt man an Pizzakartons hängen.

## Nachtrag: Läden, Büro und Gemeindezentrum (Issue #277, 2027-01-01)

Bäckerei, Kiosk, Maklerbüro und Gemeindezentrum sind eingerichtet, je Haus eine Datei. Das Format
bleibt, wie es ist. Zwei Kniffe dafür:

- **Auf einem Kulissen-Möbel:** `OnObject` kennt nur Möbel mit Funktion. Was auf einem Tisch aus der
  Kulisse an der Wand steht, ist deshalb `OnWall` mit der Tischhöhe als `height` (Blech und Radio in der
  Backstube, Tüten der Tafel). Mitten im Raum geht das nicht.
  **Überholt durch Notiz 0083:** `OnDecor` stellt etwas auf jede Kulisse, auch mitten im Raum. Die
  Schreibtische im Büro sind damit gefüllt.
- **Gestapelt:** unten `Standing`, darüber `OnWall` in der Höhe der unteren Kiste.

Vorläufig, von der Sitzung entschieden:

1. **Was verkauft wird, steht als Kulisse nicht im Verkaufsraum,** außer Brot und Brötchentüten auf den
   Theken der Bäckerei. Volle Kästen und Kisten stehen nur im Kiosklager und an der Tafel, auch wenn sie zu hat.
2. **Der Scanner steht zwischen Zahlteller und Kasse** auf der Seite des Personals. Er ist flacher als die
   Kasse und lässt die Kundschaft frei.
3. **Das Maklerbüro hat zwei Arbeitsplätze,** eine Warteecke und Aushänge in beiden Schaufenstern.
4. **Die Palette des Kistenjobs nutzt `street/euro_pallet`** statt eines neuen Modells. Ihre Grundfläche
   ist jetzt 0,144 m hoch wie das Modell, damit die Kisten aufliegen.

Lampen kamen mit #278 dazu (Notiz 0085).

## Nachtrag: Straße und Höfe (Issues #276 und #295, 2026-12-31)

**Festgelegt (Peter, 2026-12-31):** Eisenzaun am Hof von Haus A, Maschendraht am Hof von Haus B.
Die Straßenenden sperrt `street_barrier`; für die Tram (#300) bleibt dort später eine Lücke, durch
die der Spieler nicht kommt. Durch Kleinkram am Boden bis 0,3 m Höhe geht man hindurch (Frage 2).

**Standfläche.** Ein Straßenbaum ist oben 3 m breit und unten 0,3 m. Mit dem Hüllquader sperrte er
den ganzen Gehweg. Was erst über Kopfhöhe (2,0 m) auslädt, hat deshalb im Katalog `foot`: die
Grundfläche darunter, gemessen von `measure-props.py`, wenn sie mehr als 15 cm schmaler ist.
Steht ein solches Prop frei, ist nur `foot` im Weg, in Kollider, Navigation und Vorzonen. Die
Krone darf über den Rand ihres Orts ragen, in Wänden oder anderer Kulisse stecken darf sie nicht.

**Der Rand ist dicht.** `content/decor/mini/hof_zaun.ron` und `strassenenden.ron` schließen Höfe und
Straße. Beides prüft `city_graybox/tests/outdoor_rim.rs` gegen die Kollider: Ein Kreis, etwas
schmaler als der Spieler, findet keinen Weg hinaus, Türen zählen als zu. Der Irrlauf in
`city_view` kommt nicht mehr an den Rand des Geländes.

- Die Ost- und Westseite der Höfe ist zwischen Nordzaun und Hauswand 7,78 m lang. Dort stehen drei
  Felder und ein Endfeld von 1,78 m (`courtyard_fence_short`, `chainlink_fence_short`).
- Zwischen den Schranken bleiben Lücken unter 0,5 m. Die mittlere Schranke je Ende (y = 6,5 m)
  ist seit #300 der Tram gewichen; in der Lücke liegt Trittschutz als neuer Eintrag `Barred`: flach wie
  `OnFloor`, aber im Weg (Notiz 0087).
- **Festgelegt (Peter, 2027-01-01):** Auch die übrigen offenen Ränder sind zu, sonst liefe man an den Schranken vorbei:
  Tore neben Haus C und zwischen Kiosk und Gemeindezentrum, ein Verteilerkasten vor dem Spalt
  neben der Bäckerei, Maschendraht hinter der Haltestelle.

**Vorläufig, Auswahl und Plätze aller Möbel draußen.** Autos parken nur am nördlichen Rand, südlich
davon bleibt die Fahrbahn für die Tram frei. Die Laternen gehen mit der
Dunkelheit an und aus (Notiz 0085).

**Nicht aufgestellt:** `house_number` zeigt die 14, die Häuser sind 3, 5 und 7. `shop_sign` zeigt ein
Haus und hängt deshalb am Maklerbüro statt an Bäckerei und Kiosk; beide haben seit dem Nachtrag
„Hausnummern und Ladenschilder“ eigene Schilder. Der kahle Baum wartet auf Jahreszeiten.

**Schmutz** (Notiz 0069): Auch die Tonnen der Höfe verschmutzen ihre Umgebung, obwohl sie nur
Kulisse sind.

## Nachtrag: Treppenhäuser, Hauseingänge und Keller (Issue #275, 2027-01-01)

Zwei Dateien: `treppenhaeuser.ron` für die Häuser A, B und C samt Klingeln draußen, `keller.ron` für
den Keller von Haus A. Podeste, Türvorzonen und der Durchgang neben der Treppe bleiben frei.

- **Briefkästen** stehen vor der Rückwand der Treppe, gegenüber der Haustür, und damit nicht auf dem
  Weg zur Treppe.
- **Fußmatten** liegen vor jeder bewohnten Wohnung, die der Bruchbude steht in `a_flat_2.ron`.
- **Nischen:** Was vor einer Wand einen Spalt lässt, in den nur der Spieler passt, kennt die Navigation
  dort nicht. Den Spalt meldet nicht der Validator, sondern `einschalten_an_jedem_ort` in
  `city_headless/tests/autopilot_lod0.rs`. Deshalb steht die Pflanze in B2 in der Ecke.
- **Vereinfacht** sind Briefkästen (1 192 statt 2 072 Dreiecke), Klingel (740 statt 1 252), Heizkessel
  (2 702 statt 3 864) und Farbeimer (2 008 statt 2 920). Die Maße bleiben gleich.

Vorläufig, von der Sitzung entschieden:

1. **Mehr als im Issue:** Fahrräder in den Eingängen von B und C, Schuhregale, Stühle und ein
   Wäscheständer an den Flurfenstern, ein Stromkasten in B und C, die keinen Keller haben.
2. **Im Keller** dazu Fahrräder, Streugutkiste, Sperrmüll und Umzugskartons. Bedienbar ist nichts.
3. **Vor der leeren Wohnung C3** liegt alte Post statt einer Matte. Zieht dort jemand ein, bleibt das so.
4. **Briefkästen und Klingel haben acht Felder,** auch im Haus C mit drei Wohnungen.

Leuchten kamen mit #278 dazu (Notiz 0085). Offen: Das Abgasrohr des Heizkessels endet unter der Decke, statt in die Wand zu gehen.

## Nachtrag: Verdecktes nicht zeichnen (Issue #275, 2027-01-01)

Mit der vollen Kulisse fiel das Treppenhaus in der Messung unter 55 FPS im 1-%-Tief (49,2, Commit
4603270). Seit #282 erfüllt es das Ziel wieder (61,6), auch ohne diese Änderung; sie schafft Abstand.
Gezeichnet wurde alles im Sichtkegel, auch hinter Wänden.

**Entscheidung:** In First-Person fehlt im Bild, was in Räumen liegt, in die man nicht sieht
(`city_view::sight`). Vom Raum des Auges geht es durch Türen, Fenster und Treppenlöcher weiter, jede
Öffnung schränkt den Ausschnitt ein. Geschlossene Türen ohne Glas halten den Blick auf. Gerechnet wird
je Bild und immer mit ganzen Hüllquadern, also eher zu viel: Ein Test schickt aus allen Räumen und von
draußen Blicke zu jedem Stück, und keins, das frei zu sehen ist, darf fehlen.

- Dafür ist die Kulisse je Raum zusammengefasst, draußen je Feld von 8 m, statt je Stockwerk.
- Der **Schatten** eines Raums fällt nur weg, wenn der Raum nicht zu sehen ist und die Sonne nicht durch
  ihn hindurch anderswo hinscheint.
- Was durch eine Wand ragt, wird immer gezeichnet.
- Im Beobachter ändert sich nichts, dort fehlen Decken und Dächer.
- **Möbel** zeichnet die Ansicht weiter auch hinter Wänden. Sie lassen sich genauso teilen; das ist offen.

Dreiecke je Bild, gezählt beim Einlaufen von `--messen`, mit Kapseln statt Figuren und ohne
Schichtmaterial, vor #282:

| Szene | Bild vorher | nachher | Schatten vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Treppenhaus | 516 338 | 183 308 | 625 638 | 386 272 |
| davon Kulisse | 356 746 | 24 504 | 397 088 | 157 722 |
| Bäckerei | 340 948 | 272 570 | 357 634 | 336 411 |
| Übersicht | 1 046 342 | 1 043 278 | 623 250 | 617 769 |

Schatten: beide Stufen der Schattenkarte zusammen. Zeichenaufrufe gibt es kaum, Bevy fasst sie
zusammen; Durchsichtiges zeichnet es einzeln (Treppenhaus 33 vorher, 23 nachher, Übersicht 90 und 108).
Wie viel Zeit das spart, ist nicht gemessen.

**Verworfen:** Keine Schatten von Kleinkram. Alles unter 25 cm macht nur 4 % der Dreiecke in den
Schatten der Kulisse aus.

## Nachtrag: Hausnummern und Ladenschilder (2027-01-01)

**Festgelegt (Peter, 2027-01-01):** Die Häuser bekommen eigene Hausnummern (3, 5, 7), Bäckerei und Kiosk
eigene Ladenschilder.

Vorläufig, von der Sitzung entschieden:

1. **Hausnummern** sind `house_number_3`, `_5` und `_7`: Platte, Rahmen und Farben wie beim Schild mit der
   14, die eine Ziffer etwas größer. Sie hängen über der Klingel rechts neben der Haustür.
2. **Ladenschilder** sind `shop_sign_bakery` mit einer Brezel und `shop_sign_kiosk` mit einer
   Getränkeflasche: derselbe Leuchtkasten wie am Maklerbüro, nur das Zeichen ist neu. Beide Zeichen sind
   symmetrisch und damit von keiner Seite spiegelverkehrt. Sie hängen neben der Ladentür und leuchten
   immer (Notiz 0085), mit 2,1 m etwas tiefer als am Maklerbüro: Sonst verdeckt die Markise des Kiosks von
   Westen den Flaschenhals.
3. **Bäckerei, Kiosk und Gemeindezentrum** (4, 6 und 8) haben keine Hausnummer.

`city_graybox/tests/schilder.rs` vergleicht jedes Nummernschild mit der Adresse des Hauses, neben dessen Tür
es hängt, und jedes Ladenschild mit seinem Laden. Dass die Ziffer im Modell zur ID passt, prüft kein Test;
das zeigt das Vorschaubild.

In Dreiecken: 164, 152 und 124 für die Nummern (die 14 hat 192), 568 für die Brezel und 440 für die Flasche
(das Haus hat 392), zusammen 1 448. Von der anderen Straßenseite sind die Nummern bei Tag in Full HD gerade
noch zu lesen, nachts nur von nah. Die Ladenschilder sieht man entlang der Straße; von genau gegenüber zeigt
der Kasten wie am Maklerbüro nur seine Kante.
