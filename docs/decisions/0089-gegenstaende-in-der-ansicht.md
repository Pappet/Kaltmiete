# 0089 – Lose Gegenstände in der Ansicht

- **Status:** vorgeschlagen, fünf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 3 (M3, Aufgabe 3.12, Issue #127, Ansichtsteil)
- **Ergänzt:** 0046 (Gegenstände und Pfand), 0055 (Möbelmodelle)
- **Bezug:** 0066 (Kisten sofort), 0074 (Spielstände), 0079 (Figuren tragen Gegenstände), 0081
  (Pfand sammeln als Spieler)

## Kontext

Die Simulation kennt lose Gegenstände mit Raum, Lage und Drehung, die Ansicht zeichnete sie nicht. Der
Spieler kann sie seit Notiz 0081 aufheben, sah aber nichts davon.

**Stand:** Sehen und Benennen. Aufheben, Tragen und Ablegen im Bild kommen mit #177 Teil B.

## Entscheidung

### Was zu sehen ist (`city_view::loose`)

- Jeder Posten an `ItemLocation::Loose` steht an seiner Pose auf dem Boden seines Raums, mit dem Modell
  aus `GoodsDef::model`. Alle Waren, die lose liegen können, haben dort schon eins; neue Modelle braucht
  es nicht. Ohne GLB und mit `--kaesten` steht dort ein Quader, so groß wie die Größe der Ware vorgibt.
- **Abgleich statt Ereignisse:** Jedes Bild vergleicht, was zu sehen ist, mit `Items`. Neues kommt
  dazu, Fehlendes geht, alles andere bleibt unberührt. Deshalb stimmt das erste Bild nach dem Laden und nach
  jedem Zeitsprung, bei jedem Tempo blinkt nichts, und die Genauigkeit der Bewohner (LOD 0 bis 2) ist gleich.
- Stockwerk-Schnitt und Taste `M` gelten wie für Möbel.
- **Modelle sind beim Start gelesen,** bevor Bevy läuft (Notiz 0055). Der Aufnahme-Modus muss deshalb auf
  nichts Zusätzliches warten.

### Viele gleiche

Jede Ware hat je Oberfläche und Raumlicht **ein** gemeinsames Mesh, jedes Stück nur seine Lage. Bevy
zeichnet gleiche Meshes mit gleichem Material zusammen. Draußen ist das Licht überall dasselbe, ein Satz
reicht dort für alle Straßen und Höfe.

Ein gemeinsames Mesh weiß nicht, wie das einzelne Stück gedreht ist. Das Raumlicht läuft deshalb von oben
nach unten wie bei Figuren und nicht je Himmelsrichtung wie bei Möbeln.

**Gezählt** unter Lavapipe, 12:00 Uhr, Kamera über dem ganzen Viertel (zusätzliche Flaschen von Hand
hingelegt):

| lose Gegenstände | deckend | durchsichtig | Dreiecke |
| --- | ---: | ---: | ---: |
| 16, wie im Spiel | 12 | 9 | rund 17 000 |
| 117 | 12 | 78 | rund 144 000 |
| 315 | 12 | 210 | rund 390 000 |

Spalten zwei und drei sind zusätzliche Zeichenaufrufe ohne das Zusammenlegen zu Sammelaufrufen; davon gibt es
mit und ohne Gegenstände 32. Deckendes hängt an der Zahl der Sorten, nicht der Stücke. Glas zeichnet Bevy
einzeln, das kostet einen Aufruf je Flasche. Die Dreiecke sind aus den Modellen gerechnet (Bierflasche 1 286,
Dose 936, Wasserflasche 1 472). Auf einer Grafikkarte ist nichts gemessen. Die Straßen sind seit dem
Flaschensammler fast leer (Notiz 0081): In `mini_7_tage` lagen zu vier Zeitpunkten 4 bis 23 Stück.

### Fadenkreuz

- Unter dem Punkt steht der Name der Ware (`act_text::item`, reine Funktion). `Aim::Item` nennt Posten und
  Ware, damit Teil B darauf aufbaut.
- Lose Gegenstände haben keinen Körper: Man geht durch sie hindurch, wie durch kleine Kulisse (Notiz 0075).
- **4 cm Spielraum** (vorläufig): Eine Flasche ist 7 cm breit und wäre aus zwei Metern sonst schwer zu
  treffen. Wand, Möbel und Türblatt davor halten den Blick auf. Was in einem Möbel steckt, trifft er nicht.

## Alternativen

- **Je Stockwerk zusammenführen wie Möbel:** Jede aufgehobene Flasche baute alle Meshes des Stockwerks neu.
- **Beim Tick auf Ereignisse hören:** Laden, Zeitsprung und Aufnahmen bräuchten dann eigene Wege.
- **Ab einer Entfernung verbergen wie Getragenes (Notiz 0079):** Dafür ist es zu billig, und an der Grenze
  könnte es flackern.

## Folgen

- Die Simulation ist unverändert, Hashes und Snapshots auch.
- **Offen in #127:** Bewohner legen weiter an einen zufälligen Punkt im Raum, auch in LOD 0. Ihre Sachen können in
  Möbeln, Kulisse oder Treppen stecken und sind dann nicht oder nur halb zu sehen. Auf den Bildern liegt eine Dose
  in der Telefonzelle. Das Versetzen ändert die Hashes.
- Alles steht aufrecht, auch eine weggeworfene Dose. Die Simulation kennt nur die Drehung um die Hochachse.
- Nur was nicht in die Tasche passt (Werkzeugkasten, Bierkasten) wirft Schatten.

### Geprüft durch Tests

- `city_view/src/loose/tests.rs`: jedes Bild gleich dem Bestand der Simulation bei 1×, 5×, 20× und 120× und nach
  einem Tag Sprung; was liegen bleibt, behält seine Teile; gemeinsame Meshes; Schnitt; Fadenkreuz.
- `city_view/src/reload/tests.rs`: nach dem Laden wie frisch gestartet.
- `city_view/src/models/goods.rs`: jede Ware, die lose liegen kann, hat ein Modell mit Quelle.

## Vorläufig, Fragen an Peter

1. **Spielraum von 4 cm** am Fadenkreuz? Empfehlung: ausprobieren, sobald man damit aufheben kann.
2. **Alles steht aufrecht,** auch Weggeworfenes? Empfehlung: erst einmal ja; liegend sähe es echter aus, das
   ginge allein in der Ansicht.
3. **Ohne Schatten für Kleines?** Empfehlung: ja, man sieht ihn kaum.
4. **Leere Dosen und Flaschen sehen aus wie volle.** Zerdrückte Modelle gibt es schon. Empfehlung: später im
   Content umstellen.
5. **Durch einen Bierkasten hindurchgehen?** Empfehlung: ja, sonst kann man sich im Flur zustellen.
