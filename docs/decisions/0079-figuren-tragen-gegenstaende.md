# 0079 – Figuren tragen Hüte, Werkzeug, Essen und Getränke

- **Status:** vorgeschlagen, vier Punkte festgelegt, zwölf vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 3b (Issue #279)
- **Ergänzt:** 0054 (Figuren und Animationen), 0056 (Figuren als Standard)
- **Bezug:** 0044 (Raumlicht), 0046 (Pfand), 0055 (Modelle in der Ansicht)

## Kontext

Man sieht den Figuren nicht an, wer Bäcker oder Handwerker ist, und sie essen, trinken und reparieren mit
leeren Händen. Notiz 0056 sagte „Niemand hält Gerät in der Hand“ und meinte die Pistolen aus dem
Figurenpaket.

**Festgelegt (Peter, 2026-12-31):**

- „Klar dürfen Figuren etwas halten“.
- An der Probe mit seinen Figuren: Der **Sitz der Bäckermütze** passt.
- Ebenso der **Schraubenschlüssel in der Hand**.
- **Teller:** Ist beim Essen ein Tisch da, steht er auf dem Tisch, sonst bleibt er in der Hand.

## Entscheidung

**1. Eine Tabelle in der Ansicht** (`city_view::figures::gear`, `PROPS`). Je Gegenstand stehen dort
Modell, Stelle, Drehung, Verschiebung, Größe, Reichweite und eine Regel, wann er zu sehen ist.

| Gegenstand | Stelle | Wann | bis |
| --- | --- | --- | ---: |
| `baker_hat` | Kopf | Rolle `baker`, harter Arbeitsblock im Tagesplan, Ort im eigenen Betrieb | 25 m |
| `hard_hat` | Kopf | Aufgabe `craft.job`, auch auf dem Weg | 25 m |
| `beanie` | Kopf | draußen, jeder dritte Bewohner, immer dieselben | 25 m |
| `wrench` | rechte Hand | Tätigkeit mit dem Tag `repair` | 15 m |
| `toolbox_open` | freier Boden daneben | wie `wrench` | 20 m |
| `plate_meal` | auf dem Tisch, sonst linke Hand | Tag `eat_stand`, außer kaltem Essen | 15 m |
| `fork` | rechte Hand | wie `plate_meal` | 10 m |
| `bread_slice` | rechte Hand | `stove.eat_cold` | 10 m |
| `water_bottle`, `soda_can`, `beer_bottle` | rechte Hand | Getränk aus der Hand, Modell der Ware aus `goods.ron` | 10 m |
| `collector_trolley` | am Boden hinter der Figur | Aufgabe `deposit.collect_round` oder `deposit.return_all` | 20 m |
| `suitcase` | rechte Hand, hängt aufrecht | ausgezogen und auf dem Weg zur Tram (Nachtrag, Notiz 0080) | 40 m |

- **Nur abgeleitet.** Die Regeln lesen Rolle, Tagesplan, Ort, Aufgabe und Tätigkeit. Es gibt keinen neuen
  Zustand; nach dem Laden, im Zeitraffer und in Aufnahmen stimmt es deshalb von selbst.
- **An jeder Stelle nur einer,** der erste in der Tabelle: Der Handwerker trägt draußen den Helm, keine Wollmütze.
- **Bäckermütze:** Pausen im Personalraum zählen mit, der Weg zur Arbeit und der Einkauf nach der Schicht nicht.
- **In der Hand** kommt und geht alles mit der Tätigkeit. Während die Figur bei 1× noch 0,2 s lang aufsteht, ist
  die Hand schon leer.

**2. Der Sitz wird je Outfit gemessen, nicht eingetragen.** Wie groß ein Kopf ist und wie die Achsen eines
Knochens liegen, steht nur in der gebauten Datei.

- **Kopf** (`Head`): Die Ansicht sucht den kleinsten Hut (0,8 bis 1,6 mal so groß wie das Modell), unter
  den der Kopf samt Haaren passt.
- **Hand** (`Wrist`): Handfläche, Daumenseite und Griffrichtung ergeben sich aus den Ansätzen von Daumen,
  Zeigefinger und kleinem Finger.
- Fehlt ein Knochen, trägt die Figur dort nichts.
- **Eigener Hut:** `man_worker`, `man_farmer` und `woman_worker` bekommen keinen zweiten. Das ist eine
  Annahme über die Pakete, nicht geprüft.

**3. Was nicht an der Hand klebt.**

- **Teller:** An Stehtisch und Personaltisch steht er auf der Platte. Zu Hause wird vor dem Kühlschrank gegessen,
  dort hält ihn die linke Hand. Er bleibt waagerecht, auch wenn der Arm hängt.
- **Werkzeugkasten:** Er steht rechts, links oder schräg hinter der Figur, wo im selben Raum weder
  Möbel noch Kulisse (Notiz 0075) sind. Ist
  überall zu wenig Platz, fehlt er.

**4. Licht wie bei der Figur.** Mesh und Material kommen aus der Lichttextur der Räume, im Verlauf für runde
Körper. Je Gegenstand und Raum gibt es ein Mesh, das sich alle Träger teilen.

**5. Kein eigener Schatten.** Zurück ins Bild geht es 10 % näher als hinaus, wie bei den Entfernungsstufen.

**6. Ohne GLB wie bisher.** Der Start nennt fehlende Modelle und `./scripts/build-assets.sh`. `--kapseln`
schaltet auch die Gegenstände ab, `--kaesten` nicht.

## Kosten

| | Dreiecke | Meshes (Zeichenaufrufe ohne Zusammenfassen) |
| --- | ---: | ---: |
| `baker_hat` | 354 | 2 |
| `hard_hat` | 744 | 2 |
| `beanie` | 576 | 2 |
| `wrench` | 172 | 1 |
| `toolbox_open` | 808 | 4 |
| `plate_meal` | 612 | 3 |
| `fork` | 196 | 1 |
| `bread_slice` | 88 | 2 |
| `water_bottle` | 1472 | 4 |
| `soda_can` | 936 | 5 |
| `beer_bottle` | 1286 | 5 |
| `collector_trolley` | 3548 | 10 |

- Eine reparierende Figur bringt 1724 Dreiecke in 7 Meshes dazu, eine essende 808 in 4, eine Sammlerin draußen
  bis zu 4124 in 12.
- Das gilt nur, solange jemand den Gegenstand trägt und nah genug ist. In den Schatten kommt nichts dazu.
- In `mini` sammelt niemand Pfand, der Roller erscheint nur in Szenarien.
- Die Tabelle von `--messen` zählt all das nicht bei den Figuren mit. Bildrate auf einer Grafikkarte: nicht
  gemessen.

## Geprüft und ungesehen

- **Gesehen** an Kunstfiguren mit den echten Knochennamen (`scripts/figures/tests/make_packs.py`): alles aus der
  Tabelle, in den Serien `shots/figuren_gegenstaende.txt` und `shots/figuren_gegenstaende_2.txt`. Ein Test hält ihre
  Zeiten aktuell. Die Kunstfiguren strecken den rechten Arm immer zur Seite; wie Gabel, Brot und Flasche beim
  Essen und Trinken zum Mund kommen, zeigen sie nicht.
- **An den echten Figuren** hat Peter bisher Bäckermütze und Schraubenschlüssel gesehen. Offen sind alle übrigen
  Gegenstände, Haare, die durch einen Hut ragen, vor allem bei den Punks, und welche Outfits schon einen Hut haben.
  `masse_der_gegenstaende` (`city_view`) nennt die Maße je Outfit.

## Folgen

- Ein neues Getränk mit eigenem Modell braucht eine Zeile in der Tabelle; ein Test erinnert daran.
- Hüte erscheinen und verschwinden beim Wechsel des Orts, also in der Tür.
- Simulation und Hashes ändern sich nicht.

## Alternativen

- **Feste Lage je Outfit eintragen:** gälte nur für einen Bau der Figuren.
- **Beim Bau in die Figuren einbacken:** Dann trüge sie jeder immer, oder es bräuchte jedes Outfit doppelt.
- **Eigene Spalte in der Lichttextur der Figuren:** unnötig, die Farben stehen im Material.
- **Teller immer in der Hand:** Am Tisch hielte ihn die Figur neben die Platte.
- **Teller fest am Handknochen:** Zwischen zwei Bissen hängt der Arm, dann stünde der Teller senkrecht.

## Vorläufig, Fragen an Peter

Gebaut ist jeweils die Empfehlung.

1. **Größe des Schlüssels:** 22 cm wie im Modell, von weitem klein? Empfehlung: so lassen.
2. **Entfernungen** wie in der Tabelle? Empfehlung: ja.
3. **Bäckermütze die ganze Schicht,** auch in der Pause und auf der Toilette? Empfehlung: ja, ständiges Auf- und
   Absetzen fiele mehr auf.
4. **Welche Outfits haben schon einen Hut?** Angenommen sind Arbeiter, Bauer und Arbeiterin. Empfehlung: in
   den Bildern nachsehen und die Liste anpassen.
5. **Kein Schatten?** Empfehlung: ja, das spart Dreiecke in der Schattenkarte.
6. **Punks mit hohen Haaren:** Hut trotzdem aufsetzen? Empfehlung: ja, bis ein Bild stört.
7. **Helm auch auf dem Weg** zum Auftrag und zurück? Empfehlung: ja, so erkennt man den Handwerker auf der Straße.
8. **Wollmütze für jeden dritten, nur draußen?** Drinnen ist sie sofort weg. Empfehlung: ja.
9. **Welche Hand geht beim Essen und Trinken zum Mund?** Angenommen ist die rechte. Empfehlung: an den Bildern
    prüfen; ist es die linke, tauschen Gabel, Brot und Getränke die Seite.
10. **Flasche zwischen zwei Schlucken:** Der Arm hängt, die Flasche zeigt nach vorn. Empfehlung: hinnehmen, wenn es
    nicht auffällt, sonst wie den Teller aufrecht halten.
11. **Einkaufsroller** folgt starr und schwenkt in Kurven mit? Empfehlung: ja.
12. **Leitungswasser** bleibt ohne Glas, dafür gibt es kein Modell. Empfehlung: so lassen.
