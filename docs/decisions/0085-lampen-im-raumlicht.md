# 0085 – Lampen gehen mit dem Raumlicht

- **Status:** vorgeschlagen, fünf Punkte vorläufig
- **Datum:** 2027-01-01
- **Phase:** 4 (Issue #278)
- **Ergänzt:** 0044 (Tageslicht), 0055 (Möbelmodelle, Frage 2), 0075 (Kulisse)
- **Berührt:** 0068 (Lichtschalter)

## Kontext

**Festgelegt (Peter, 2026-12-30):** Licht wird am Schalter geschaltet (Notiz 0068). Im Raum hing
bisher aber keine Lampe, und Leuchtendes an Modellen leuchtet immer: Es hat ein eigenes
Material mit festem `emissive`. Eine Lampe soll leuchten, solange das Raumlicht brennt, und aus
im Raumlicht liegen wie jedes andere Ding. Ein Material je Lampe oder Raum kostete
Zeichenaufrufe und müsste bei jedem Wechsel geändert werden.

## Entscheidung

**1. Das Leuchten steht in der Lichttextur.** `LightMap` hat unter ihren 22 Zeilen sechs weitere
je leuchtender Oberfläche von Lampen, eine je Blickrichtung. Ihr Texel ist

> Raumlicht × Farbe der Oberfläche + Leuchten aus dem Modell × Stärke der Lampe

- Die Stärke ist dieselbe Zahl, mit der die Lampe den Raum erhellt (`Lamps` in `daylight`), und
  wird im selben Aufruf gemalt. Überblenden, Nachleuchten, Zeitlicht, Öffnungszeit und Schalter
  gelten damit ohne eigene Regel, und im Zeitraffer blinkt die Lampe nicht öfter als der Raum.
- Alle Lampen mit derselben Oberfläche teilen sich ein Material. Gemalt wird weiter nur die
  Textur, kein Mesh und kein Material ändert sich.
- Ohne Lampen ist die Textur wie vorher.

**2. Welche Props Lampen sind, steht in `models/decor.rs`** (`LAMPS`), nicht im Content. Alles
andere Leuchtende (Anzeigen, Glut, Kassen) leuchtet weiter immer. Der Test
`jede_lampe_im_katalog_geht_mit_dem_licht` schlägt an, wenn ein neues Prop nach Lampe heißt und
fehlt.

**3. Das Licht an Hängeschrank und Spiegelschrank zählt als Lampe** (vorläufig, Frage 1).

**4. Im Arbeitslicht und bei „Max“ sind alle Lampen aus** (vorläufig, Frage 2), wie das
Raumlicht auch.

**5. Draußen folgen Lampen der Dunkelheit** (vorläufig, Frage 3): voll an ab 50 ‰
Außenhelligkeit, aus ab 150 ‰, der Schwelle der Räume. Dazwischen blenden sie über, morgens von
07:14 bis 07:35 und nachmittags von 16:25 bis 16:46. Sie hängen nur an der Uhr. Das gilt für die
sieben Straßenlaternen. Einen hellen Fleck auf dem Gehweg machen sie nicht: Das Raumlicht kennt
draußen nur eine Helligkeit, echte Lichtkegel wären ein eigenes Issue mit Messung.

**6. Wo Lampen hängen** (vorläufig, Frage 4), steht in `content/decor/mini/lampen.ron` und
`wohnungen_lampen.ron` und
`treppenhaus_lampen.ron`:

| Raum | Lampe |
| --- | --- |
| Bruchbude, Zimmer und Bad | nackte Birne |
| Bäckerei (Laden), Gemeindesaal | je zwei Pendelleuchten mit Milchglas |
| Backstube, Pausenraum, Kiosk, Lager, Maklerbüro, Tafel, Schlafsaal, Notbad, Waschraum | Leuchtstoffröhren |
| Wohnungen: Wohn- und Schlafzimmer | Pendelleuchte mit Milchglas in der Mitte |
| Wohnungen: Bad | Leuchtstoffröhre |
| Treppenhäuser | Wandleuchte, im Erdgeschoss zwei, darüber je Stockwerk eine |
| Keller | vier Kellerleuchten mit Schutzkorb an den Wänden |

In einem Teil der Wohnzimmer steht eine Stehlampe, in `mini` in 9 von 13. Den Platz sucht eine
Vorlage (Notiz 0083), nach allem aus `wohnungen.ron`. Deckenlampen stehen einzeln im Content: Ihre
Stelle ist die Mitte des Raums und hängt an keinem Möbel. Die leere Wohnung C3 bleibt ohne.

Alle hängen über 2,0 m und haben deshalb keinen Kollider (Notiz 0075).

## Alternativen

- **Ein Material je Raum:** bei 65 Räumen bis zu 65 Materialien je Oberfläche, und jeder Wechsel
  baut welche neu.
- **Echte Lichtquellen:** in Notiz 0044 verworfen, sie scheinen ohne Schatten durch die Wände.
- **Eine zweite Textur nur für Lampen:** ginge genauso, wäre aber eine weitere Ressource, die im
  selben Takt gemalt werden müsste.
- **Ein Feld `lamp` im Katalog:** `props.ron` ist aus den Modellen erzeugt, die nicht wissen, was
  eine Lampe ist.

## Folgen

- Simulation, Hashes und Spielstände bleiben gleich. Die Prüfsumme des Contents ändert sich wie
  bei jeder Kulisse.
- Die 22 Lampen in Innenräumen bringen 17 240 Dreiecke, 33 Meshes und 9 Materialien. Die Zahl der
  Sammelaufrufe blieb in Bruchbude, Bäckerei und Übersicht gleich, auch für Schatten und Glas
  (Lavapipe, 12:00). Die Bildrate auf einer Grafikkarte ist nicht gemessen.
- Neue Lampen brauchen nur einen Eintrag im Content. Eine neue Oberfläche kostet sechs Zeilen zu
  je 66 Texeln.
- Die Röhre leuchtet kühl, das Raumlicht bleibt warm (Notiz 0044): Jeder Raum hat dieselbe
  Lichtfarbe.
- Altert Kulisse einmal (#282), müssen die Schirme ihr Leuchten behalten.
- Vier Leuchten sind vereinfacht, in Dreiecken: Pendelleuchte 744 statt 1 464, Stehlampe 748 statt
  1 472, Wandleuchte 642 statt 1 178, Kellerleuchte 1 206 statt 3 214.
- Offen: Ladenschilder leuchten weiter immer.

## Fragen an Peter

1. **Gehen die Lichter an Hänge- und Spiegelschrank mit dem Raumlicht?** Vorläufig ja.
2. **Lampen im Arbeitslicht aus?** Vorläufig ja.
3. **Straßenlaternen zur selben Helligkeit wie das Licht in Räumen?** Vorläufig ja.
4. **Passen nackte Birnen in die Bruchbude und Röhren in Läden und Büro?** Vorläufig ja. Das
   Issue nannte überall die Pendelleuchte; die Röhre kam erst danach dazu.
5. **Stört die kühle Röhre im warmen Raumlicht?** Vorläufig bleibt es so.
