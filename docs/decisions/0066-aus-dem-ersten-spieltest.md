# 0066 – Aus dem ersten Spieltest: Kisten, Kasse, Rückblick

- **Status:** vorgeschlagen, zwei Punkte festgelegt, zehn vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-30
- **Phase:** 4 (M4, Issue #245)
- **Ergänzt:** 0061 (Kassieren), 0062 (Tagesrückblick), 0064 (Gelegenheitsjobs)
- **Bezug:** 0024 (Joints und Schlangen), 0035 (Möbel), 0051 (Speicherstand), 0059 (Zeitraffer)

## Kontext

Peter hat am 30.12.2026 zum ersten Mal selbst gespielt. Drei Dinge störten den Ablauf: Eine Kiste
aufzuheben dauerte drei Spielminuten, an der Kasse blieb zu wenig Zeit, um zu verstehen, was zu tun
ist, und der Rückblick kam in einer Nacht zweimal. Palette, Regal und Brett sahen aus wie Platzhalter.

## Entscheidung

### Kisten sofort

**Festgelegt (Peter, 2026-12-30):** Kiste anvisieren, `E`, und sie ist sofort in der Hand.

- Aufnehmen und Abstellen dauern von Hand einen Tick (`gig::is_instant`). Der Vertrag in
  `interactions.ron` und der Autopilot bleiben bei drei Minuten.
- Das Fadenkreuz trifft jede Kiste auf der Palette und im Regal. Gemeint ist dann das Möbel darunter;
  einzelne Kisten kennt die Simulation nicht.
- Annehmen, Zurückgeben und die Reparatur dauern wie bisher.

### Modelle

Brett und Regal zeigen `notice_board.glb` und `shelving_rack.glb`, jede Kiste `cardboard_box.glb`, auch
in der Hand. Fehlt eine Datei, steht dort wie bisher ein Kasten. Für die Palette gibt es kein Modell.

- Das Regal ist jetzt 1,01 × 0,46 m groß und 1,81 m hoch wie sein Modell und steht näher an der Wand.
- Der Tag `wall_mounted` sagt: Das Modell hängt an der Rückseite der Grundfläche und darf flacher sein als
  sie. Die Grundfläche reicht weiter bis zum Boden, damit niemand im Brett steht.
- Schatten werfen einfache Quader statt der Kartons.

### Kassieren ohne Zeitlimit

**Festgelegt (Peter, 2026-12-30):** Kassieren hat kein Zeitlimit. Die Leute stellen sich an und werden
einer nach dem anderen abkassiert.

- Eine Bezahlung von Hand dauert, bis der Spieler fertig ist, `K` oder `F` drückt oder der Autopilot
  übernimmt. Zeit kostet keine Qualität mehr, nur falsches Wechselgeld (−0,2 und −0,4).
- **So geht es:** Das Ende steht immer höchstens eine Spielminute entfernt. Einen Tick vorher schiebt
  `till::serve` es eine Minute weiter und verlängert um dieselbe Zeit die Fristen der Kundin und aller, die
  in dieser Schlange stehen (Geduld, Höchstdauer des Tasks). Solange er kassiert, gibt also niemand
  auf. Hört er auf, egal wie, hört nur das Schieben auf, und jede Frist läuft weiter, wo sie stand.
  So kann niemand hängen bleiben, und es gibt keinen neuen Zustand.
- **Nur wer wartet,** bekommt die Zeit: Zwischen zwei Kunden laufen die Fristen normal.
- **Zweite Kasse:** Steht dort Personal, bedient es die Schlange weiter.
- **Tempo:** Schneller als 1× gibt er nach spätestens einer Spielminute ab. Sonst stünde der Laden bei 20×
  im Nu stundenlang. In der Ansicht geht das ohnehin nicht, dort ruhen die Tasten 2 bis 5.
- **Ladenschluss und Schichtende:** Der laufende Kunde darf zu Ende bezahlen, auch Stunden später. Wer noch
  ansteht, gibt nach seiner üblichen Geduld auf, und das Personal macht Feierabend. Nach der Schicht endet der Dienst mit
  diesem Kunden; bezahlt wird die Schicht nicht länger.
- **Wegzug:** Verschwindet einer von beiden, ist der andere frei wie bei Bewohnern.
- **Laden:** Eine Bezahlung aus einem alten Stand hatte ein festes Ende. Kurz davor rückt es jetzt weiter.
- **Rückgeld steht da** (vorläufig): Der Kasten zeigt Summe, Bekommenes, Rückgeld und Hingelegtes. Der Zeitbalken
  entfällt.

### Rückblick einmal je Nacht

Bisher schloss jeder Schlaf ab vier Stunden den Zeitraum, also um 00:40 und noch einmal um 05:50.
Jetzt gilt (vorläufig):

- Der Rückblick kommt **beim Aufwachen zwischen 04:00 und 20:00**, wenn er seit dem letzten Rückblick
  zusammen vier Stunden geschlafen hat, **höchstens einmal je Tag**. Ein Tag beginnt um 04:00.
- Wacht er vorher auf und schläft wieder ein, zählt der Schlaf zusammen, und der Rückblick am Morgen
  umfasst die ganze Zeit.
- Wacht er vorher auf und **bleibt wach,** kommt der Rückblick um 04:00. Sonst ginge er verloren.
- Wer am Tag schläft, bekommt ihn beim Aufwachen, spätestens um 04:00.
- Neu gespeichert ist nur die Schlafzeit seit dem letzten Rückblick (`Recap::slept`). In alten Ständen
  fehlt sie und beginnt bei null.

### Ohne Spieler

Kein Hash ändert sich: Seed 1, `--days 3`, `--check-determinism`, mit und ohne `--nav grid`.

## Alternativen

- **Kisten als eigene Objekte in der Simulation:** verworfen, die Zahl auf der Palette genügt.
- **Ein sehr hohes Zeitlimit an der Kasse:** verworfen. Irgendwann schlüge es doch zu, und die Schlange
  hätte vorher aufgegeben.
- **Ein Ende im Unendlichen:** verworfen. Ereignissprung, Speichern und jede Frist der Wartenden bräuchten
  Sonderfälle, und ein Fehler ließe die Kundin für immer stehen.
- **Die Fristen der Wartenden anhalten und merken:** verworfen, das wäre neuer Zustand, der beim Laden
  und bei jedem Weggang stimmen muss.
- **Rückblick zu fester Uhrzeit:** verworfen, er würde Tagschläfer wecken. Nur wer nachts wach bleibt,
  bekommt ihn um 04:00.

## Folgen

- Ein Spieler, der von Hand im Dienst steht und nichts tut, hält seine Kundin beliebig lange fest. Läufe
  ohne Ansicht müssen deshalb abschließen, abgeben oder gehen.
- `player::limit_ticks` und `TIMEOUT_QUALITY` gibt es nicht mehr.
- Drei GLB-Dateien mehr müssen gebaut sein (`./scripts/build-assets.sh`).

### Geprüft durch Tests

- `city_sim/src/player/gig/tests.rs`: von Hand ein Tick, im Autopilot drei Minuten.
- `city_sim/src/player/till/tests.rs`: drei Stunden an einem Kunden mit wachsender Schlange, Fristen danach,
  Wegzug, Ladenschluss, eine ganze Nacht mit Speichern und Laden, voller Lauf gegen Ereignissprung.
- `city_sim/src/player/recap/tests.rs`: 00:40 und 05:50, wach bis zum Morgen, Schlaf am Tag.
- `city_headless/tests/kassieren.rs` (Release): zehn Kunden und Nachspielen.
- `city_view`: Zielen auf eine Kiste, Kasse mit den Tasten ohne Zeitlimit, Passung der Modelle.

## Vorläufig, Fragen an Peter

1. **Rückgeld steht da.** Empfehlung: so lassen, bis das Kassieren sitzt; danach vielleicht abschaltbar.
2. **Falsches Wechselgeld** kostet weiter Qualität, die noch nichts bewirkt. Empfehlung: so lassen.
3. **Niemand in seiner Schlange wird ungeduldig,** solange er kassiert. Empfehlung: ausprobieren. Zu leicht?
   Dann könnten sie nach langer Zeit murren, ohne zu gehen.
4. **Bedürfnisse laufen weiter:** Wen er Stunden stehen lässt, der wird hungrig und müde, geht aber nicht.
   Empfehlung: so lassen.
5. **Nach Schichtende** gibt es für den letzten Kunden kein Geld extra. Empfehlung: so lassen.
6. **Rückblick zwischen 04:00 und 20:00, höchstens einmal je Tag.** Empfehlung: ausprobieren.
7. **Wer nachts wach bleibt, sieht ihn um 04:00,** und das Spiel hält dafür an. Empfehlung: so lassen, sonst
   erst nach dem nächsten Schlaf.
8. **Kiste und Möbel sind ein Ziel:** Welche Kiste er ansieht, ist gleich. Empfehlung: so lassen.
9. **Der Autopilot braucht weiter drei Minuten je Kiste.** Empfehlung: so lassen, er soll nicht schneller verdienen.
10. **Die Palette ist noch ein Kasten,** ein Modell fehlt. Empfehlung: eins bauen, wenn der Rest steht.
    Erledigt mit #277: Sie nutzt `street/euro_pallet`.
