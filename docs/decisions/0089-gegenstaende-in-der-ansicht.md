# 0089 – Gegenstände in der Ansicht: sehen, aufheben, tragen, ablegen

- **Status:** vorgeschlagen, vierzehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 3 (M3, Aufgabe 3.12, Issue #127, Ansichtsteil) und 4 (M4, Aufgabe 4.15 Teil B, Issue #177)
- **Ergänzt:** 0046 (Gegenstände und Pfand), 0055 (Möbelmodelle)
- **Bezug:** 0066 (Kisten sofort), 0074 (Spielstände), 0079 (Figuren tragen Gegenstände), 0081
  (Pfand sammeln als Spieler)

## Kontext

Die Simulation kennt lose Gegenstände mit Raum, Lage und Drehung, die Ansicht zeichnete sie nicht. Der
Spieler kann sie seit Notiz 0081 aufheben, sah aber nichts davon.

**Stand:** Der erste Teil (#127) zeigt und benennt sie, der zweite (#177 Teil B) lässt den Spieler
zugreifen.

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

### Zugreifen (`city_view::carry`)

| Taste (zu Fuß) | Wirkung |
| --- | --- |
| `E` | hebt auf, was im Fadenkreuz liegt; in der offenen Tasche die gewählte Zeile |
| `Q` | nächste Zeile, wie an Möbeln |
| `V` | legt ab, was er in der Hand hat, sonst das erste aus der Tasche; **gehalten** zeigt sie erst, wo |
| `I` | Tasche auf und zu |
| `C` | nächster Gegenstand, bei offener Tasche |

- **Kein zweites Angebot:** Griffe sind Zeilen desselben Angebots unter dem Fadenkreuz (`act::Offer`,
  `Row::does`), mit derselben Auswahl, denselben Absagen und derselben Meldung. Am losen Gegenstand steht
  „Aufheben“, darüber Name und Pfand. In der Tasche stehen Ablegen, Umlagern, Trinken oder Essen und
  Wegwerfen. Am Mülleimer kommt „… hineinlegen“ für den gewählten Gegenstand dazu, wenn er so etwas
  nimmt.
- **Gesendet** wird `UseItem` mit der Pose davor, bei jedem Tempo. Er bleibt dabei nicht stehen, nur beim Verzehren.
- **Ablagestelle:** dort, wohin er sieht, zwischen 0,35 m und 1,6 m vor dem Fuß und nicht hinter Wand oder
  Möbel. Liegt dort schon etwas, rückt sie so weit daneben, dass beide Stücke Platz haben (mindestens 4 cm Luft): Die Simulation ließe zwei Flaschen an derselben
  Stelle zu, im Bild wären sie eine. Danach versetzt die Simulation wie in Notiz 0081.
- **Vorschau:** ein durchscheinendes Modell an genau der Stelle, an der er danach liegt. Ginge es nicht, fehlt
  sie, und der Grund steht in der Zeile oder in der Meldung.
- **In der Hand:** Was auf einem Handplatz liegt, hängt vor der Kamera, rechts oder links, `Bulky` mittig, ohne
  Modell als Quader. Was in der Tasche ist, sieht man nicht. Die Regel „erst die Tasche, dann die Hand“
  (Notiz 0046) gilt auch hier: Eine aufgehobene Flasche verschwindet also in der Tasche, solange dort Platz ist.
- **Fallen:** 0,3 Echtsekunden aus der Hand an die Stelle, nur im Bild. In der Simulation und für das Fadenkreuz
  liegt er sofort dort. Nach dem Laden, in Aufnahmen und im Beobachter fällt nichts.
- Im Autopilot geht nichts davon; er schließt die Tasche.

### Eine Abfrage in der Simulation

`SimWorld::player_item_option(item, action)` sagt, was `UseItem` jetzt ergäbe: die Pose nach dem Versetzen
oder den Grund der Absage. Sie ruft dieselbe Prüfung auf wie der Griff selbst und ändert nichts; es gibt also keine zweite
Fassung der Regeln in der Ansicht. Ein Test vergleicht Auskunft und Griff im selben Tick: frei, Möbel, Tür, zu weit,
volle Hände, fremd, unbezahlt.

Gefragt wird je Bild nur für das, was zu sehen ist: das Ziel am Fadenkreuz, die Zeilen der offenen Tasche und die
gezeigte Ablagestelle, höchstens fünf Mal. Gemessen sind 2 bis 4 µs je Frage
(lokal, optimierter Testbau), also unter 20 µs je Bild; ohne Ziel und mit geschlossener Tasche wird nichts gefragt.

## Alternativen

- **Je Stockwerk zusammenführen wie Möbel:** Jede aufgehobene Flasche baute alle Meshes des Stockwerks neu.
- **Beim Tick auf Ereignisse hören:** Laden, Zeitsprung und Aufnahmen bräuchten dann eigene Wege.
- **Ablegen mit Umschalten** (`V` zeigt, `V` legt): zwei Drücke für das Häufigste. Halten und Loslassen ist
  einer, und wer nur tippt, legt sofort ab.
- **Ziffern für die Tasche:** zu Fuß vergeben, für Warten und Schlafen.
- **Eigene Taste je Griff:** sechs neue Tasten, von denen man vier selten braucht.
- **Immer erst in die Hand nehmen:** hätte die Regeln für alle geändert.
- **Ab einer Entfernung verbergen wie Getragenes (Notiz 0079):** Dafür ist es zu billig, und an der Grenze
  könnte es flackern.

## Folgen

- Die Simulation ist unverändert, Hashes und Snapshots auch.
- **Offen in #127:** Bewohner legen weiter an einen zufälligen Punkt im Raum, auch in LOD 0. Ihre Sachen können in
  Möbeln, Kulisse oder Treppen stecken und sind dann nicht oder nur halb zu sehen. Auf den Bildern liegt eine Dose
  in der Telefonzelle. Das Versetzen ändert die Hashes.
- Alles steht aufrecht, auch eine weggeworfene Dose. Die Simulation kennt nur die Drehung um die Hochachse.
- Nur was nicht in die Tasche passt (Werkzeugkasten, Bierkasten) wirft Schatten.

- Werkzeug, Ersatzteile und leere Kästen wird der Spieler jetzt wieder los (Merkposten aus #201).
- Die Tastenliste ist voll: `E` und `Q` stehen dort in einer Zeile, ebenso `I` und `V`.
- Aufnahmeserien können zugreifen (`griff`) und die Tasche zeigen (`tasche`).
- Der Inhalt eines Mülleimers ist nicht zu sehen. Heraus kommt er weiter nur mit „durchsuchen“.

### Geprüft durch Tests

- `city_sim/src/player/hands/tests.rs`: Auskunft gleich Griff.
- `city_view/src/carry/tests.rs`: alle Griffe mit den Tasten im ganzen Spiel, Vorschau gleich Ergebnis, Fallen ohne
  Hüpfen bei 1× bis 120×, volle Hände, Mülleimer, Autopilot, Liste.

- `city_view/src/loose/tests.rs`: jedes Bild gleich dem Bestand der Simulation bei 1×, 5×, 20× und 120× und nach
  einem Tag Sprung; was liegen bleibt, behält seine Teile; gemeinsame Meshes; Schnitt; Fadenkreuz.
- `city_view/src/reload/tests.rs`: nach dem Laden wie frisch gestartet.
- `city_view/src/models/goods.rs`: jede Ware, die lose liegen kann, hat ein Modell mit Quelle.

## Vorläufig, Fragen an Peter

1. **Spielraum von 4 cm** am Fadenkreuz? Empfehlung: ausprobieren, sobald man damit aufheben kann.
2. **Alles steht aufrecht,** auch Weggeworfenes? Empfehlung: erst einmal ja; liegend sähe es echter aus, das
   ginge allein in der Ansicht.
3. **Ohne Schatten für Kleines?** Empfehlung: ja, man sieht ihn kaum.
4. **Leere Dosen und Flaschen sehen aus wie volle,** obwohl es zerdrückte Modelle gibt? Empfehlung: ja. Sie haben
   Pfand und gehen in den Automaten, zerdrückt sähen sie nach „kein Pfand“ aus (#271). Voll und leer
   unterscheidet der Hinweis am Fadenkreuz.
5. **Durch einen Bierkasten hindurchgehen?** Empfehlung: ja, sonst kann man sich im Flur zustellen.
6. **Tasten `I`, `C`, `V`?** Empfehlung: ausprobieren.
7. **`V` halten zeigt die Stelle, loslassen legt ab?** Empfehlung: ja.
8. **Aufgehobenes verschwindet in der Tasche,** solange Platz ist? Empfehlung: so lassen; die Zeile „Dabei“ oben
   links zählt mit.
9. **Ablegen höchstens 1,6 m weit,** obwohl die Regeln 2 m erlauben? Empfehlung: ja, so lehnt die Simulation nie wegen der
   Entfernung ab.
10. **Fallen in 0,3 s?** Empfehlung: ausprobieren.
11. **4 cm Luft** zwischen nacheinander Abgelegtem? Empfehlung: ja.
12. **Die Tasche hält die Zeit nicht an** und er kann dabei gehen? Empfehlung: ja.
13. **Keine Meldung nach einem gelungenen Griff?** Empfehlung: ja, man sieht es.
14. **Lage in der Hand:** rechts unten, Großes tiefer. Empfehlung: ansehen.
