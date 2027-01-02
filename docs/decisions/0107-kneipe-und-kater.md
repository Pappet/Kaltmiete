# 0107 – Kneipe und Kater

- **Status:** vorgeschlagen, sechs Punkte festgelegt (Notiz 0105), vierzehn vorläufig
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
- **Karte:** Bier 2,50 €, Bier und Korn 4,00 €, Limonade 2,00 €, Kaffee 1,80 €, Bulette mit Salat 4,50 €.
  Ohne Pfand und ohne Größe, denn nichts davon verlässt den Gastraum. Gewählt wird nach der Regel `pub_drink` in
  `balance.ron`; wer gewissenhaft ist, trinkt seltener Alkohol.
- **Personal:** Wirt (Di–Do) und Bedienung (Fr–So), je 190 € die Woche. Die Stellen haben die bisher Arbeitslosen aus
  `a_flat_5` und `b_flat_4`. Die in `a_flat_4` und `b_flat_1` ändern Szenarien oder ziehen in ihnen weg, die in Haus C
  wohnen später beim Spieler.
- **Wer nicht geht:** wer unter 50 € in der Haushaltskasse hat, wie beim Getränk am Kiosk, und wer Miete schuldet
  (neue Bedingung `NoRentArrears`). Auch der Autopilot des Spielers geht nicht hin (`residents_only`).
- **Laufkundschaft:** 100 € je Öffnungstag, unsichtbar wie überall. Darin ist die Aushilfe (K4) schon eingerechnet.
- **Fast alles im Content.** Neuer Regelcode sind nur die zwei Bedingungen darüber, die Vertretung und der Abzug
  fürs Duschen außer Haus (beides unten).

### Was die Probe aus Notiz 0105 nicht gezeigt hatte

- **Das WC braucht die Öffnungszeit des Gastraums.** Ohne sie hielt die Aktionswahl es für die nächste Toilette, auch bei
  geschlossener Kneipe. Auf 15 von 24 Seeds fand dann jemand über zwei Stunden keine. Mit Öffnungszeit auf keinem.
- **Zwei Bestellplätze.** Wer losgeht, hält seinen Platz schon unterwegs frei. Mit einem kamen nur 17 statt 22 Gäste je Abend.
- **Der Slot des Stuhls liegt hinter der Lehne.** Vorn steht der Tisch, und dort dürfte nach Notiz 0083 keine Kulisse stehen.
  Wo die Figur sitzt, sagt die Ansicht.
- **Vertretung an einzelnen Tagen.** Die Regel aus Notiz 0094 kannte nur Betriebe, in denen alle dieselben Tage
  arbeiten. Sie sucht jetzt die Rolle, die an dem Tag Dienst hätte, und springt auch ein, wenn nur einer der beiden
  weggezogen ist. Bäckerei und Kiosk verhalten sich wie vorher.
- **Mieter vertranken die Miete.** In einem Haus, dessen Mieter ohne Arbeit und im Rückstand sind, nahm der Spieler als
  Vermieter nur noch 127 bis 132 € je Woche ein statt 150 bis 157 €, und ein Haushalt wurde geräumt. Seit
  Mietschuldner nicht mehr in die Kneipe gehen, sind es wieder 149 bis 151 € (Seeds 1–3), ohne Räumung.
- **Nach der Kneipe duschten viele im Gemeindezentrum,** weil es ein paar Schritte näher liegt: 13 bis 16 % aller
  Duschen statt vorher 6 bis 7 %. Wer zu Hause eine Dusche hat, bewertet fremde jetzt fünf Punkte schlechter
  (`away_bath_points`). Wer keine hat, für den ändert sich nichts.
- **Der Spieler schlief in der eiskalten Wohnung weiter.** Fiel am Wochenende die Heizung aus, legte er sich bei 7 °C hin, und die
  Behaglichkeit sank im Schlaf unter 10. Das kam in 128 Läufen von „Vom Mieter zum Vermieter“ einmal vor, mit Kneipe wie
  ohne, jetzt aber auf einem geprüften Seed. Im Autopilot steht er nun auf (`autopilot_wakes_below`), und es kommt nicht mehr vor. Für Bewohner gilt das nicht: In einer
  kalten Wohnung fand sonst ein Pendler keinen Schlaf mehr (1 von 144 Jahresläufen).
- **Die letzte Kiste kam nach Ladenschluss.** Der Autopilot fängt im Kistenjob keine Kiste mehr an, mit der er erst
  danach fertig würde. Die Lücke gab es schon, mit der Kneipe traf sie ein Testlauf.

## Kater

- **Auslöser** `Alcohol`: Jedes Glas wirkt zwei Stunden nach, mehrere nacheinander. Stehen nach einem Glas mindestens fünf
  Stunden an, ist es zu viel. Das sind drei Bier in einer Stunde oder vier in dreien; Bier und Korn zählt als zwei.
- **Beginn:** wenn alles abgebaut ist, nach einem Abend also nachts oder am Morgen.
- **Müder:** Energie und Spaß sinken 1,3-mal so schnell, 8 bis 12 Stunden lang. Die Werte stammen aus dem Projektplan
  („Kater“), der „bis 14:00“ sagt.
- **Schlechter bei der Arbeit, der Spieler:** Beim Kassieren erreicht er höchstens 80 % Qualität, und damit weniger Bonus.
  Kassieren und Reparaturen dauern ein Viertel länger. Kisten nur im Autopilot, denn von Hand geschieht das
  sofort, und die Arbeit ist der Weg (Notiz 0066).
- **Schlechter bei der Arbeit, die Bewohner:** Kassieren, Backen und Reparieren dauern ebenso ein Viertel länger
  (`duration_by_tag`). Die Schlange rückt langsamer vor, und der Bäcker schafft weniger Bleche. Eine eigene
  Arbeitsqualität haben Bewohner nicht. Pendler arbeiten außerhalb und sind deshalb nur müder.
- **Keine Krankmeldung.** Ein Kater kostet keine Schicht und keinen Wochenlohn.
- **Kein Aufschaukeln:** Wer verkatert trinkt, bekommt keinen zweiten obendrauf. Erst nach dem Ende kann ein neuer beginnen.
- **Gilt für jedes Getränk mit `alcohol` in `goods.ron`,** also auch für die Flasche Bier vom Kiosk, und für den
  Spieler genauso.
- **Anzeige:** „Kater, zu viel getrunken · noch etwa 9 h“ unter den Bedürfnissen. Der Text kommt aus dem neuen Feld `cause`.
- **Zustand:** Die Zeit bis zum Abbau steht im vorhandenen Auslösezähler (`TriggerProgress`). Neu ist nur die Quelle
  `StatusSource::Alcohol`. Speichern geht beim Trinken und im Kater.

## Messwerte

Seeds 1 bis 72, je 56 Tage (`mini_56_tage`), wenn nichts anderes dasteht.

| | kleinster / mittlerer / größter Seed |
| --- | ---: |
| Besuche je offenem Abend | 22,6 / 23,8 / 25,0 |
| Kater je Woche im ganzen Viertel (30 Bewohner) | 1,1 / 2,1 / 4,1 |

- **Wann Gäste kommen** (Seeds 1–12, je 28 Tage): wie in der Probe aus Notiz 0105 nach Feierabend und ab 21 Uhr, dazwischen ist sie fast
  leer. Di bis Do sind höchstens 8 zugleich da, sonntags 10. Jeder Bewohner war in vier Wochen mindestens einmal da.
- **Ein Kater ist selten:** Im Schnitt trifft er jeden Bewohner alle vierzehn Wochen einmal. In zwölf Läufen zu 28 Tagen waren es 119.
- **Er kostet nichts Großes:** Krankschichten und Lohnausfall sind mit Kneipe so hoch wie ohne (59 und 62 Schichten in
  allen 72 Läufen). Sie kommen von kalten Wohnungen.
- **Vermieter-Teil:** In den sechs Lagen aus dem Test `leistung`, je 24 Seeds, verliert der Spieler das Haus nie, vorher wie nachher. In
  der Lage mit verschlissener Einrichtung bleibt vorher wie nachher auf 3 von 24 Seeds kurz eine Rate offen, höchstens 11 €.
- **Bäckerei und Kiosk** setzen mit Bewohnern weniger um, die Bäckerei 232 statt 240 €, der Kiosk 856 statt 925 € je Woche (die Kneipe 373 €). Arbeitsstunden von Bäckern und Handwerkern und die Zeit mit leeren
  Auslagen bleiben gleich (Seeds 1–24, 28 Tage).
- **Duschen im Gemeindezentrum:** 3 bis 5 % aller Duschen, vor der Kneipe 6 bis 7 %.
- **LOD 0:** `lod0_3_tage` mit Raster-Navigation ist grün und deterministisch, die Wege zwischen den Tischen passen.
- **Haushalte** haben nach 56 Tagen im Mittel (Median) 6.456 statt 6.675 €, die Kneipe 8.876 €.
- **Geldband** beider Jahresläufe: neu gemessen, Zahlen und Ursachen in Notiz 0048.

### Eine Prüfung wird weicher

Der Test `mit_nebenjobs_haelt_er_das_haus` verlangte bisher, dass in keiner Lage je eine Rate offen bleibt. Das galt schon vorher
nur auf seinen Seeds 1 bis 3. Gemessen ohne und mit Kneipe, je 24 Seeds, 57 Tage, normale Balance und verschlissene Einrichtung:

| | ohne Kneipe | mit Kneipe |
| --- | ---: | ---: |
| Haus verloren | 0 | 0 |
| Rate offen auf | 3 Seeds (9, 19, 22) | 3 Seeds (1, 9, 22) |
| höchstens offen | 11,22 € | 5,16 € |
| am längsten offen | 7 Tage (Seed 9) | 7 Tage (Seed 9) |

- **Ursache:** Der Autopilot zahlt kurz vor der allerersten Rate bis zu drei Reparaturen zu 67 bis 91 €. Die Kneipe ändert nur, auf
  welchem Seed es gerade nicht reicht.
- **Neu:** Nur in dieser einen Lage darf eine Rate offen sein, und sie muss spätestens am nächsten Zahltag beglichen sein. In den
  fünf anderen Lagen bleibt es bei „nie offen“, und das Haus bleibt überall seins. Dafür prüft der Test jetzt die Seeds
  1 bis 9, den schlimmsten Fall eingeschlossen.
- **Verworfen: eine Reserve des Autopilots,** bevor er den Handwerker bestellt. Als Probe gemessen, 24 Seeds, dieselbe Lage:

| Reserve | Rate offen auf | ein Mangel wartet über 72 h auf | längste Wartezeit |
| ---: | ---: | ---: | ---: |
| keine | 3 Seeds | 1 Seed | 77 h |
| 50 € | 3 Seeds | 2 Seeds | 75 h |
| 100 € | 2 Seeds | 9 Seeds | 221 h |

Sie löst es nicht und lässt Mieter warten, wie schon in Notiz 0097.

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
9. **Der Autopilot geht nie in die Kneipe.** Er hält das Geld zusammen, sonst fehlten in schlechten Wochen ein paar
   Euro für Miete und Raten. „Entscheidet wie ein Bewohner“ (Notiz 0058) hat damit eine dritte gewollte Ausnahme neben
   Arbeitssuche und Pfandsammeln, das Aufstehen aus Punkt 14 ist die vierte. Empfehlung: so lassen; Ausgehen ist die Entscheidung des Spielers.
10. **Arbeit mit Kater dauert ein Viertel länger.** Empfehlung: so lassen und im Spiel ansehen.
11. **Wer Miete schuldet, geht nicht in die Kneipe,** auch wenn er Geld hat. Empfehlung: so lassen.
12. **Duschen außer Haus zählt fünf Punkte weniger.** Empfehlung: so lassen.
13. **Darf die erste Rate ein paar Tage offen bleiben,** wenn gleich nach dem Kauf viel kaputtgeht? Empfehlung: ja, solange sie am
    nächsten Zahltag beglichen ist. Der Test prüft es so, die Bedingung ist weicher als vorher.
14. **Der Autopilot steht auf, wenn es ihm im Schlaf zu kalt wird.** Empfehlung: so lassen.

## Folgen

- **Spielstände von vorher laden nicht mehr** (festgelegt). Der Ladefehler nennt den fehlenden Betrieb.
- **Ansicht:** Tresen, Stühle, Tische und schlichte Lampen sind zu sehen, Gäste sitzen. Die Tür geht wie jede Ladentür von selbst auf
  (Notiz 0068). Übrige Einrichtung und Ladenschild kommen mit K3,
  Bestellen von Hand mit K2. Schaltet der Spieler den Autopilot nach dem Bezahlen aus, kann er sich an einen Stuhl setzen
  und austrinken, sonst bliebe das Glas in seiner Tasche.
- **Report:** neue Zeile `kneipenbesuche`; der Kater steht in den vorhandenen Zeilen `status_*`.
- Kommt ein zweites Lokal dazu, kennt `BestPlaceOfType("pub")` beide. Die Freizeit (Notiz 0067) kennt weiter nur den Kiosk.
