# 0105 – Konzept: eine Eckkneipe für das Viertel

- **Status:** vorgeschlagen, sechs Fragen an Peter
- **Datum:** 2027-01-02
- **Phase:** nach dem MVP (erster neuer Ort)
- **Ergänzt:** 0026 (Betriebe), 0063 (Feste Stelle), 0067 (Freizeit), 0075 (Kulisse)
- **Bezug:** 0003 (MVP-Schnitt, damals ohne Eckkneipe), 0045 (Status-Effekte), 0048 (Balancing), 0051 (Speicherstand),
  0094 (Vertretung), Issue #159 (Schlaf am Abend)

**Festgelegt (Peter, 2027-01-01):** Nach dem Vermieter-Teil kommen neue Orte, zuerst die Kneipe. Leitstil ist Berlin
in den 90ern, etwas modernere Technik, aber altbackener Stil. Alles andere hier ist ein Vorschlag; gebaut ist nichts.

## Kurz gesagt

- **Wo:** Im Erdgeschoss von Haus B ist die Hälfte rechts vom Treppenhaus noch nie ausgebaut worden. Dort passt die
  Kneipe hinein, ohne dass etwas weichen muss.
- **Kommen Gäste?** Ja, rund 22 am Tag, aber nicht wie in einer echten Kneipe. Voll ist es nach Feierabend und ab 21
  Uhr. **Von etwa 18:30 bis 20:30 ist sie fast leer,** weil dann das Viertel schläft.
- **Warum sie sich trotzdem lohnt:** Für das Bedürfnis „Soziales“ gibt es heute fast nichts. Es liegt bei fast allen
  nahe null.
- **Aufwand:** Die Seite der Bewohner ging in der Probe ganz ohne neuen Code. Die meiste Arbeit steckt in
  Spielerseite, Einrichtung und Tests.

## Kommen abends Gäste?

Gemessen im heutigen Viertel, Seeds 1–12, je 14 Tage. Wach von 30 Bewohnern, Median (kleinster bis größter Wert):

| Uhrzeit | Mo–Do | Sa | So |
| --- | ---: | ---: | ---: |
| 12:00 | 30 (29–30) | 30 (29–30) | 29 (26–30) |
| 17:00 | 9 (5–14) | 5 (3–8) | 2 (0–4) |
| 18:00 | 2 (1–4) | 3 (2–4) | 0 (0–1) |
| **19:30** | **0 (0–2)** | **0 (0–2)** | **2 (0–5)** |
| 21:00 | 3 (0–8) | 4 (1–7) | 11 (8–16) |
| 22:00 | 8 (4–12) | 12 (7–17) | 17 (14–22) |

Es gilt also weiter, was in #159 steht: Wer von der Arbeit kommt, schläft sofort. Ab 21 Uhr sind die Ersten wieder
wach, ausgeschlafen und ohne Beschäftigung.

### Probe mit einer Kneipe

Um nicht zu raten, habe ich eine einfache Kneipe als Content gebaut, außerhalb des Repos: Gastraum in Haus B, eine
Theke, acht Plätze, Bier und Essen, je Abend eine Person am Tresen. Ein Besuch dauert 30 bis 55 Minuten und hebt
Soziales und Spaß. Die Probe hat keine Laufkundschaft. Seeds 1–12, je 28 Tage, Di–So 16–23 Uhr. Gäste im Gastraum,
Mittel über die Stunde:

| | 16 | 17 | 18 | 19 | 20 | 21 | 22 | höchstens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Di–Do | 0,6 | 2,7 | 1,5 | 0,3 | 0,4 | 2,0 | 3,1 | 8 |
| Sa | 1,9 | 4,7 | 1,7 | 0,7 | 0,6 | 3,3 | 5,5 | 9 |
| So | 1,3 | 2,7 | 0,6 | 0,7 | 2,9 | 6,4 | 5,9 | 10 |

- **22 Besuche je Öffnungstag,** an keinem Wochentag im Mittel unter 18. Jeder der 30 Bewohner war mindestens einmal
  da.
- Die Kneipe hält einige wach: Um 17:00 sind Mo–Do 12 statt 9 wach. Um 19:30 bleibt es bei 1 bis 2.
- **Soziales:** heute im Mittel 4 von 100 bei Wachen in der Freizeit um 10 Uhr, mit Kneipe 16. Abends um 21 Uhr rund
  23 statt 6.
- Bewohner sehen rund ein Fünftel weniger fern und kochen rund ein Zehntel weniger. Haushalte haben nach vier Wochen
  im Median 50 bis 100 € weniger, der Kiosk rund 160 €.
- **Alle Erwartungen der Szenarien halten:** `mini_14_tage` auf den Seeds 1–12, `mini_7_tage` auf 1–4, `mini_56_tage`
  auf 1 und 2.

### Andere Öffnungszeiten, und wenn der Schlaf sich ändert

| Variante | Besuche je Öffnungstag | wann |
| --- | ---: | --- |
| 16–23 Uhr (Empfehlung) | 22 | Feierabend und ab 21 Uhr |
| 11–23 Uhr | 35 | zwei Drittel vor 14 Uhr, ab 17 Uhr weniger als in der ersten |
| 16–23 Uhr, am Tag fast kein Schlaf (grobe Probe) | 46 | Di–Do von 17 bis 20 Uhr im Mittel über 5 Gäste zugleich |

Die zweite und dritte Zeile liefen auf den Seeds 1–8, mit etwas anderer Besetzung. Die dritte ist **kein Vorschlag,**
sie zeigt nur die Ursache: Das Loch am Abend kommt vom Schlaf, nicht von der Kneipe. **Festgelegt (Peter, 2026-12-23,
#159):** Der Schlaf bleibt vorerst, wie er ist. Die Kneipe funktioniert ohne diese Änderung und wird von selbst
voller, falls sie einmal kommt.

## Was der Spieler davon hat

| | erster Schritt | später |
| --- | --- | --- |
| **Essen und Trinken** | Bier, Limonade, Kaffee und ein warmes Essen am Platz, auch wenn Kiosk und Bäckerei zu sind | wechselndes Tagesgericht |
| **Gesellschaft, Spaß** | Sitzen am Platz hebt Soziales und Spaß | in Gesellschaft mehr als allein; Dart, Musikbox |
| **Geld** | – | Schicht am Tresen mit dem Kassieren aus Notiz 0061, abends statt morgens |
| **Kontakte, Gerüchte** | – | Aushang und Tresengespräch: wer eine Wohnung sucht, wo ein Mieter unzufrieden ist, welcher Job frei ist |

**Gerüchte** sollen nur sagen, was in der Simulation stimmt, nie etwas Erfundenes. Freundschaften zwischen Bewohnern
gibt es im Code noch nicht. Der Projektplan sieht ihren Ausbau erst in Phase 6 vor, die Kneipe braucht sie nicht.

**Die Bewohner** kommen nach der Arbeit oder in der Freizeit, bestellen, setzen sich, gehen wieder. Gespräche sind
nicht zu hören und kein eigenes System. Spielautomat und Dart stehen anfangs nur als Kulisse da, um Geld spielt
niemand.

**Alkohol** ist zuerst ein Getränk wie am Kiosk, ohne Rausch. Es gibt immer Alkoholfreies. Der Projektplan nennt
„Kater“ und „Sucht“ als Status-Effekte; beide gibt es noch nicht (Frage 4).

## Betrieb

- **Öffnung:** Di–So 16–23 Uhr, montags Ruhetag. Länger geht heute nicht: Betriebe dürfen nicht über Mitternacht
  öffnen, und eine Schicht endet spätestens um 23:30. Das prüft der Content beim Laden.
- **Personal:** zwei Bewohner, die heute arbeitslos sind, werden Wirt und Bedienung, je drei Abende, immer einer am
  Tresen (Frage 3). Fällt jemand aus, kommt eine Vertretung (Notiz 0094). Die Probe lief auch mit zweien zugleich und
  zwei Theken ohne Verstoß, brachte aber nicht mehr Gäste und kostete doppelt. Eine Ablösung mitten am Tag braucht
  überlappende Schichten, sonst schließt der Laden kurz.
- **Preise:** Bier 2,50 €, Essen 4,50 €. Am Kiosk kosten die Flasche 1,80 € und der Imbiss 3,00 €. Gezapftes hat kein
  Pfand.

**Trägt sich das?** Aus der Probe, je Woche:

| | Betrag |
| --- | ---: |
| Verkauf an Bewohner abzüglich Einkauf | rund 300 € |
| Lohn für zweimal drei Abende, rund 9 € je Stunde | −380 € |
| **fehlt** | **rund 80 €, also 14 € je Öffnungstag** |

Allein von den Bewohnern lebt die Kneipe also knapp nicht. Wie Bäckerei (290 € am Tag) und Kiosk (220 €) bekommt sie
Laufkundschaft, die man nicht sieht. Vorschlag: **100 € je Öffnungstag.** Ein Test verlangt, dass dieses Geld allein
Löhne und Ware deckt, auch die offene Stelle für den Spieler. Mit vier Abenden zu fünf Stunden (44 € je Abend,
Stundenlohn wie in der Bäckerei) sind das 556 € Lohn die Woche gegen 600 €. Das Geldband aus Notiz 0048 ist danach neu zu prüfen.

## Ort

| | A: Haus B, Erdgeschoss rechts | B: Maklerbüro umnutzen | C: neues Haus an der Haltestelle |
| --- | --- | --- | --- |
| Platz | 8 × 12 m, heute ein geschlossener Block | 8 × 12 m | frei, südlich der Haltestelle |
| Was weicht | nichts, der Papierkorb bleibt, wenn die Tür daneben sitzt | das Büro, in dem der Spieler sein Haus kauft | Zaun hinter der Haltestelle |
| Wege | eine Tür zum Gehweg, sonst alles wie bisher | wie bisher, das Büro braucht einen neuen Ort | ein Gebäude mehr, Wege und Außenrand neu |
| Bild | Kneipe im Mietshaus, darüber Wohnungen | ebenso | steht allein, am ehesten eine „Ecke“ |
| Navigation | zwei bis drei Räume mehr | neue Möbel | neue Hülle, Kollider, Fenster, Dach |
| Hashes | ändern sich | ändern sich | ändern sich |

**Empfehlung: A.** Nur A ist erprobt: Der Content-Validator fand dort keinen Fehler. Aufteilung: vorn der Gastraum (8 × 8 m,
Schaufenster zur Straße), hinten Lager mit Personalecke und ein Gäste-WC. Das WC war nicht Teil der Probe. Mit leeren
Räumen an dieser Stelle ändern sich die Hashes, das Verhalten aber offenbar nicht (gleich viele Rechenschritte an drei
Tagen).

## Props

**Im Repo, noch nirgends eingesetzt, passen in die Kneipe** (Kennung aus `content/decor/props.ron`, in Klammern die
Dreiecke):

| Platz | Props |
| --- | --- |
| Tresen | `pub_counter` (3 426), `beer_tap` (3 276), `back_bar_shelf` (2 604), `liquor_bottle` (1 544), `cash_drawer` (936) |
| Gäste | `beer_glass_pils` (2 072), `cafe_booth_seat` (1 796), `cafe_bistro_table` (2 772), `coffee_cup_saucer` (2 786) |
| Wand | `jukebox_wall` (3 816), `dartboard_cabinet` (3 778), `slot_machine` (4 266) |
| Decke | `pub_pendant_lamp` (3 218), als Lampe im Code schon eingetragen |
| Kleinkram | `coin_pile` (964), `banknote_stack` (160), `wet_floor_sign` (1 208) |

Die Vorschaubilder der größeren Stücke zeigen dunkles Holz, Messing und rotes Kunstleder, ohne Marken oder lesbare
Namen.

**Schon anderswo im Einsatz, hier noch einmal:** `bar_stool`, `bar_table`, `dining_table`, `chair`, `menu_board_wall`,
`a_frame_sign`, `coat_rack`, `ashtray_full`, `crt_tv`, `curtains`, `picture_frame`, `beer_crate`, `plate_meal`,
`radiator_old`, `toilet`.

**Passt nicht:** `espresso_machine`, `coffee_grinder`, `cafe_counter`, `pastry_display_stand` und `cake_slice_plate`
gehören in ein Café, `change_machine`, `coin_dryer` und Ähnliches in einen Waschsalon, die `barber_*`-Stücke in einen
Friseur.

**Fehlt wirklich:** nur ein **Ladenschild** mit Bierglas wie die Schilder von Bäckerei und Kiosk. Schön wären später
Bierdeckel und ein Sparschrank an der Wand.

Sparsam aufstellen: Ein Glas, ein Hocker oder eine Lampe hat je 2 000 bis 3 200 Dreiecke, und davon stehen viele da.
Im Pull Request steht deshalb die Summe, und Peter misst danach mit `--messen`.

## Aufteilung

| PR | Inhalt | braucht | Spielstand | Hashes ohne Spieler |
| --- | --- | --- | --- | --- |
| K1 | Räume, Tür, Möbel, Betrieb, Rollen, Waren, Aufgaben der Bewohner, Laufkundschaft, Szenario, Kennzahlen | – | alte Stände laden nicht mehr (Frage 6) | **ändern sich,** einmal für alles |
| K2 | Spieler: bestellen, sitzen, essen und trinken; Texte, Sitzen auf dem Hocker, Glas in der Hand | K1 | gleich | gleich |
| K3 | Kulisse, Lampen, Ladenschild | K1 | gleich | gleich ohne Körper; mit Navigation ändern Möbel im Weg die Wege |
| **bis hier: erster Schritt** | | | | |
| K4 | Aushilfe am Tresen, vier Abende, kassieren | K2 | gleich, die Stelle gibt es schon als Zustand | gleich, wenn K1 das Geld dafür einrechnet |
| K5 | Aushang und Gerüchte | K2 | voraussichtlich neu: was er schon gehört hat | gleich |
| K6 | Kater, falls gewünscht | K1 | neuer Status-Effekt, dazu ein Zähler der Getränke | **ändern sich,** wenn er auch für Bewohner gilt |
| K7 | Dart und Musikbox zum Benutzen | K3 | gleich | **ändern sich,** wenn Bewohner sie nutzen |

- **Reihenfolge:** K1 allein. Danach K2 und K3 nebeneinander, dann K4 und K5 nebeneinander. K6 und K7 nur, wenn Peter
  sie will.
- **Warum K1 so groß ist:** Jeder Teil davon ändert alle Hashes, mehrere Snapshots und den Sollwert der CI. Zusammen
  passiert das nur einmal. Räume ohne Betrieb hätten außerdem niemandem etwas gebracht.
- **Zu begründen in K1:** die Snapshots der Tagesabläufe, denn Bäcker, Pendler und Rentner gehen nun aus. Die Probe
  rechnete an Tag 2 und 3 rund ein Zehntel mehr Schritte.
- **Danach:** Mit mehreren Lokalen müsste auch die Freizeit (Notiz 0067) mehr als einen Laden kennen. Für eine Kneipe
  ist das nicht nötig.

## Ausblick: Hausbesetzer

Beides berührt sich nur beim Platz. Einen zweiten unausgebauten Block derselben Größe gibt es im Obergeschoss von Haus
C. Den lässt dieses Konzept frei. Außerdem wäre die Kneipe ein guter Ort, um von leeren Wohnungen zu hören (K5).

## Alternativen

- **Warten, bis der Schlaf geändert ist:** nicht nötig. Die Kneipe hat auch so Gäste.
- **Öffnen über Mitternacht:** braucht Umbau an Betrieben, Tagesplan und Schichten. Um 23:30 sind im Median 0 bis 1
  Bewohner wach.
- **Sichtbare Gäste von außerhalb:** füllten das Loch am Abend, sind aber ein eigenes System. Laufkundschaft ist
  bisher überall unsichtbar (Notiz 0026).
- **Nur ein Getränk mehr am Kiosk:** behebt den Mangel an Gesellschaft nicht und bringt keinen neuen Ort.

## Fragen an Peter

1. **Wo soll die Kneipe hin?** Im Erdgeschoss von Haus B, rechts vom Eingang, ist ein Platz so groß wie das Maklerbüro
   noch nicht ausgebaut. Alternativ ein eigenes neues Haus an der Haltestelle, das mehr Arbeit macht. **Empfehlung:**
   Haus B.
2. **Wann soll sie offen sein?** Von 16 bis 23 Uhr ist sie nach Feierabend und ab 21 Uhr besucht, dazwischen (etwa
   18:30 bis 20:30) fast leer, weil die Bewohner dann schlafen. Ab 11 Uhr kämen mehr Gäste, aber vor allem mittags.
   **Empfehlung:** Dienstag bis Sonntag 16 bis 23 Uhr, und das Loch am Abend hinnehmen.
3. **Wer arbeitet dort?** Zwei Bewohner, die heute arbeitslos sind, bekommen die Stellen. Oder es ziehen zwei Neue
   ein; dafür müsste man Wohnungen umverteilen. **Empfehlung:** die zwei Arbeitslosen.
4. **Soll Alkohol eine Wirkung haben?** Möglich ist: gar keine, oder ein Kater am nächsten Tag (müder, schlechtere
   Arbeit), wenn man abends zu viel trinkt. Wackelndes Bild oder Sucht wären weitere Schritte. **Empfehlung:** zuerst
   keine Wirkung, später der Kater, für Spieler und Bewohner gleich.
5. **Was soll der Spieler zuerst dort können?** Im ersten Schritt nur Gast sein: bestellen, sitzen, essen, trinken.
   Die Arbeit am Tresen käme direkt danach. **Empfehlung:** so, dann ist früher etwas zu sehen.
6. **Dürfen alte Spielstände ungültig werden?** Ein neuer Betrieb fehlt in jedem alten Stand, und das Spiel lehnt ihn
   dann ab. Eine Umrechnung ist möglich, kostet aber zusätzliche Arbeit. **Empfehlung:** einmal neu anfangen, außer du
   hängst an einem Stand.

Die Zahlen für Preise, Lohn und Laufkundschaft und die Ausstattung sind Vorschläge und lassen sich später im Content
ändern. Sie brauchen jetzt keine Entscheidung.

## Wie gemessen wurde

Stand `main` f9e9fb2, ohne Spieler und ohne Navigation in LOD 0. Ein eigenes Messprogramm und der Probe-Content liegen
nicht im Repo. Die Wachen sind alle 30 Minuten gezählt; wach ist, wer gerade nicht `bed.sleep` ausführt. Erwartungen
und Ladeprüfung kommen aus `city_headless` (`--scenario`, `--validate`, `--load`, `--check-determinism --days 3`) mit
`--content` auf die Probe.

**Nicht geprüft:** die Kneipe im Bild, Bildrate, der Spieler darin, Körper in LOD 0 zwischen den Tischen, Gäste-WC,
Laufkundschaft, die Aushilfe und alkoholfreie Getränke.
