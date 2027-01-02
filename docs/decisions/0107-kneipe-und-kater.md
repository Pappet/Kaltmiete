# 0107 – Kneipe und Kater

- **Status:** vorgeschlagen, sechs Punkte festgelegt (Notiz 0105), neun vorläufig
- **Datum:** 2027-01-02
- **Phase:** nach dem MVP (Aufgaben K1 und K6 aus Notiz 0105)
- **Ergänzt:** 0026 (Betriebe), 0045 (Status-Effekte), 0094 (Vertretung), 0105 (Konzept)
- **Bezug:** 0046 (Getränke), 0048 (Geldband), 0051 (Speicherstand), 0076 (Kassieren), 0083 (Kulisse)

Ort, Öffnungszeit, Personal, Kater, Reihenfolge und das Ende alter Spielstände hat Peter am 2027-01-02
festgelegt (Notiz 0105). Diese Notiz beschreibt, wie es gebaut ist.

## Kneipe

- **Räume** in Haus B, Erdgeschoss rechts: Gastraum 8 × 8 m mit eigener Tür zum Gehweg, Lager mit Personaltisch,
  Wasserhahn und Toilette, Gäste-WC. Der Füllblock an dieser Stelle entfällt.
- **Besuch:** Ein Gast bestellt am Ausschank, zahlt am Tresen und sitzt 25 bis 45 Minuten an einem der zehn Stühle.
  Das hebt Soziales um 35 und Spaß um 20, dazu kommt die Ware. Zwei Aufgaben: `pub.drink` und `pub.meal`, das Essen nur
  bei Hunger unter 70.
- **Karte:** Bier 2,50 €, Bier und Korn 4,00 €, Limonade 2,00 €, Kaffee 1,80 €, Bulette mit Kartoffelsalat 4,50 €.
  Ohne Pfand und ohne Größe, denn nichts davon verlässt den Gastraum. Gewählt wird nach der Regel `pub_drink` in
  `balance.ron`; wer gewissenhaft ist, trinkt seltener Alkohol.
- **Personal:** Wirt (Di–Do) und Bedienung (Fr–So), je 190 € die Woche. Die Stellen haben die bisher Arbeitslosen aus
  `a_flat_5` und `b_flat_4`. Die in `a_flat_4` und `b_flat_1` ändern Szenarien oder ziehen in ihnen weg, die in Haus C
  wohnen später beim Spieler.
- **Laufkundschaft:** 100 € je Öffnungstag, unsichtbar wie überall. Darin ist die Aushilfe (K4) schon eingerechnet.
- **Alles im Content.** Für die Kneipe selbst kam kein neuer Regelcode dazu, bis auf die Vertretung (unten).

### Was die Probe aus Notiz 0105 nicht gezeigt hatte

- **Das WC braucht die Öffnungszeit des Gastraums.** Ohne sie hielt die Aktionswahl es für die nächste Toilette, auch bei
  geschlossener Kneipe. Auf 15 von 24 Seeds fand dann jemand über zwei Stunden keine. Mit Öffnungszeit auf keinem.
- **Zwei Bestellplätze.** Wer losgeht, hält seinen Platz schon unterwegs frei. Mit einem kamen nur 17 statt 22 Gäste je Abend.
- **Der Slot des Stuhls liegt hinter der Lehne.** Vorn steht der Tisch, und dort dürfte nach Notiz 0083 keine Kulisse stehen.
  Wo die Figur sitzt, sagt die Ansicht.
- **Vertretung an einzelnen Tagen.** Die Regel aus Notiz 0094 kannte nur Betriebe, in denen alle dieselben Tage
  arbeiten. Sie sucht jetzt die Rolle, die an dem Tag Dienst hätte, und springt auch ein, wenn nur einer der beiden
  weggezogen ist. Bäckerei und Kiosk verhalten sich wie vorher.

## Kater

- **Auslöser** `Alcohol`: Jedes Glas wirkt zwei Stunden nach, mehrere nacheinander. Stehen nach einem Glas mindestens fünf
  Stunden an, ist es zu viel. Das sind drei Bier in einer Stunde oder vier in dreien; Bier und Korn zählt als zwei.
- **Beginn:** wenn alles abgebaut ist, nach einem Abend also nachts oder am Morgen.
- **Wirkung:** Energie und Spaß sinken 1,3-mal so schnell, der Spieler kassiert 20 % schlechter. Nach 8 bis 12 Stunden
  ist er vorbei. Die Werte stammen aus dem Projektplan („Kater“), der „bis 14:00“ sagt.
- **Keine Krankmeldung.** Er kostet keine Schicht und keinen Lohn. Bewohner haben keine Arbeitsqualität, ihre Arbeit wird
  also nicht schlechter, nur müder werden sie.
- **Kein Aufschaukeln:** Wer verkatert trinkt, bekommt keinen zweiten obendrauf. Erst nach dem Ende kann ein neuer beginnen.
- **Gilt für jedes Getränk mit `alcohol` in `goods.ron`,** also auch für die Flasche Bier vom Kiosk, und für den
  Spieler genauso.
- **Anzeige:** „Kater, zu viel getrunken · noch etwa 9 h“ unter den Bedürfnissen. Der Text kommt aus dem neuen Feld `cause`.
- **Zustand:** Die Zeit bis zum Abbau steht im vorhandenen Auslösezähler (`TriggerProgress`). Neu ist nur die Quelle
  `StatusSource::Alcohol`. Speichern geht beim Trinken und im Kater.

Messwerte folgen, sobald alle Tests laufen.

## Alternativen

- **Gläser je Abend zählen:** bräuchte eine Grenze für „Abend“ und einen neuen Zustand. Der Abbau ergibt beides von selbst.
- **Kater als Krankmeldung ab einer Stärke:** kostete Lohn und öffnete Betriebe schlechter. Peter will ihn spürbar, nicht
  bedrohlich.
- **Zwei Leute je Abend:** kostet doppelt und bringt keine Gäste (Notiz 0105).
- **Alte Stände umrechnen:** nicht nötig, von Peter entschieden.

## Vorläufig, Fragen an Peter

1. **Grenze zum Kater:** drei Bier in einer Stunde oder vier in dreien. Empfehlung: so lassen und im Spiel ansehen.
2. **Dauer und Stärke:** 8 bis 12 Stunden, Energie und Spaß sinken 1,3-mal so schnell. Empfehlung: so lassen.
3. **Keine Krankmeldung durch einen Kater.** Empfehlung: so lassen.
4. **Ein Hinweis im Moment des Trinkens** („Das war eins zu viel“) fehlt noch; der Spieler liest es erst am Morgen in der
   Statuszeile. Empfehlung: mit K2 ergänzen, wenn er dort selbst bestellt.
5. **Preise** wie oben. Empfehlung: so lassen.
6. **Wie oft Bewohner was bestellen:** etwa 40 Bier, 30 Kaffee, 22 Limonade und 8 Bier mit Korn von 100. Empfehlung: so lassen.
7. **Laufkundschaft 100 €.** Empfehlung: so lassen.
8. **Lohn 190 € für drei Abende,** rund 9 € je Stunde wie im Kiosk. Empfehlung: so lassen.
9. **Der Spieler im Autopilot geht auch in die Kneipe,** wenn er über 50 € hat. Empfehlung: so lassen; er soll leben wie
   ein Bewohner.

## Folgen

- **Spielstände von vorher laden nicht mehr** (festgelegt). Der Ladefehler nennt den fehlenden Betrieb.
- **Ansicht:** Tresen, Stühle und Tische sind zu sehen, Gäste sitzen. Übrige Einrichtung, Lampen und Ladenschild kommen mit K3,
  Bestellen von Hand mit K2. Schaltet der Spieler den Autopilot nach dem Bezahlen aus, kann er sich an einen Stuhl setzen
  und austrinken, sonst bliebe das Glas in seiner Tasche.
- **Report:** neue Zeile `kneipenbesuche`; der Kater steht in den vorhandenen Zeilen `status_*`.
- Kommt ein zweites Lokal dazu, kennt `BestPlaceOfType("pub")` beide. Die Freizeit (Notiz 0067) kennt weiter nur den Kiosk.
