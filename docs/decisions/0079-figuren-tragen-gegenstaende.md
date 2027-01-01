# 0079 – Figuren tragen Mütze und Werkzeug

- **Status:** vorgeschlagen, ein Punkt festgelegt, acht vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 3b (Issue #279)
- **Ergänzt:** 0054 (Figuren und Animationen), 0056 (Figuren als Standard)
- **Bezug:** 0044 (Raumlicht), 0055 (Modelle in der Ansicht)

## Kontext

Man sieht den Figuren nicht an, wer Bäcker ist, und repariert wird mit leeren Händen. Notiz 0056 sagte
„Niemand hält Gerät in der Hand“ und meinte die Pistolen aus dem Figurenpaket.

**Festgelegt (Peter, 2026-12-31):** „Klar dürfen Figuren etwas halten“.

Gebaut ist zuerst eine Probe mit Bäckermütze und Schraubenschlüssel. Der Rest der Tabelle aus dem
Issue folgt, wenn Peter sie an seinen Figuren gesehen hat.

## Entscheidung

**1. Eine Tabelle in der Ansicht** (`city_view::figures::gear`, `PROPS`). Je Gegenstand stehen dort
Modell, Stelle, Drehung, Verschiebung, Größe, Reichweite und eine Regel, wann er zu sehen ist.

| Gegenstand | Stelle | Wann |
| --- | --- | --- |
| `baker_hat` | Kopf | Rolle `baker`, harter Arbeitsblock im Tagesplan, Ort im eigenen Betrieb |
| `wrench` | rechte Hand | laufende Tätigkeit mit dem Tag `repair` |
| `suitcase` | rechte Hand | ausgezogen und auf dem Weg zur Tram (Nachtrag, Notiz 0080) |

- **Nur abgeleitet.** Die Regeln lesen Rolle, Tagesplan, Ort und Tätigkeit. Es gibt keinen neuen
  Zustand; nach dem Laden, im Zeitraffer und in Aufnahmen stimmt es deshalb von selbst.
- **Mütze:** Pausen im Personalraum zählen mit, der Weg zur Arbeit und der Einkauf nach der Schicht nicht.
- **Schlüssel:** Er kommt und geht mit der Tätigkeit. Während die Figur bei 1× noch 0,2 s lang aufsteht, ist
  die Hand schon leer.

**2. Der Sitz wird je Outfit gemessen, nicht eingetragen.** Wie groß ein Kopf ist und wie die Achsen eines
Knochens liegen, steht nur in der gebauten Datei.

- **Kopf** (`Head`): Die Ansicht sucht den kleinsten Hut (0,8 bis 1,6 mal so groß wie das Modell), unter
  den der Kopf samt Haaren passt. Er endet 10 cm mal Größe unter dem Scheitel.
- **Hand** (`Wrist`): Handfläche, Daumenseite und Griffrichtung ergeben sich aus den Ansätzen von Daumen,
  Zeigefinger und kleinem Finger.
- Fehlt ein Knochen, trägt die Figur nichts.
- **Eigener Hut:** `man_worker`, `man_farmer` und `woman_worker` bekommen keinen zweiten. Das ist eine
  Annahme über die Pakete, nicht geprüft.

**3. Licht wie bei der Figur.** Mesh und Material kommen aus der Lichttextur der Räume, im Verlauf für runde
Körper. Je Gegenstand und Raum gibt es ein Mesh, das sich alle Träger teilen.

**4. Kein eigener Schatten.** Ab 25 m (Mütze) und 15 m (Schlüssel) ist nichts mehr zu sehen, zurück geht es
10 % näher, wie bei den Entfernungsstufen.

**5. Ohne GLB wie bisher.** Der Start nennt fehlende Modelle und `./scripts/build-assets.sh`. `--kapseln`
schaltet auch die Gegenstände ab, `--kaesten` nicht.

## Kosten

| | Dreiecke | Meshes (Zeichenaufrufe ohne Zusammenfassen) |
| --- | ---: | ---: |
| `baker_hat` | 354 | 2 |
| `wrench` | 172 | 1 |
| beide Bäcker und ein Handwerker in `mini` | 880 | 5 |

Das gilt nur, solange jemand sie trägt und nah genug ist. In den Schatten kommt nichts dazu. Die Tabelle von
`--messen` zählt sie nicht bei den Figuren mit. Bildrate auf einer Grafikkarte: nicht gemessen.

## Geprüft und ungesehen

- **Gesehen** an Kunstfiguren mit den echten Knochennamen (`scripts/figures/tests/make_packs.py`): Die Mütze
  sitzt über der Stirn, im Gehen, am Ofen und an der Theke. Der Schlüssel liegt beim Knien in der Hand.
- **Ungesehen** an den echten Figuren: Haare, die durch die Mütze ragen, vor allem bei den Punks; ob die
  Finger im Clip den Griff umschließen; ob der Schlüssel im Möbel steckt; welche Outfits schon einen Hut
  haben. `masse_der_gegenstaende` (`city_view`) nennt die Maße je Outfit, sobald sie gebaut sind.
- Die Serie `shots/figuren_gegenstaende.txt` zeigt beides nah. Ein Test hält ihre Zeiten aktuell.

## Folgen

- **Für den Rest der Tabelle** genügen Einträge bei Hüten, bei Gegenständen in der linken oder rechten Hand und
  neben den Füßen (`toolbox_open`, `collector_trolley`). Die letzten beiden Stellen sind nur durch Tests
  gedeckt.
- **Mehr als ein Eintrag** ist beim Getränk nötig: Die Regel muss dort die Ware in der Hand kennen, und je
  Ware braucht es eine Zeile.
- Simulation und Hashes ändern sich nicht.

## Alternativen

- **Feste Lage je Outfit eintragen:** gälte nur für einen Bau der Figuren, und hier hat sie niemand vor sich.
- **Beim Bau in die Figuren einbacken:** Dann trüge sie jeder immer, oder es bräuchte jedes Outfit doppelt.
- **Eigene Spalte in der Lichttextur der Figuren:** unnötig, die Farben stehen im Material.

## Vorläufig, Fragen an Peter

Gebaut ist jeweils die Empfehlung.

1. **Sitz der Mütze:** Endet sie 10 cm unter dem Scheitel richtig? Empfehlung: an den Bildern entscheiden.
2. **Lage des Schlüssels:** quer in der Faust, Maul beim Daumen, rechte Hand? Empfehlung: ja.
3. **Größe des Schlüssels:** 22 cm wie im Modell, von weitem klein? Empfehlung: so lassen.
4. **Entfernungen:** Mütze bis 25 m, Schlüssel bis 15 m? Empfehlung: ja.
5. **Mütze die ganze Schicht,** auch in der Pause und auf der Toilette? Empfehlung: ja, ständiges Auf- und
   Absetzen fiele mehr auf.
6. **Welche Outfits haben schon einen Hut?** Angenommen sind Arbeiter, Bauer und Arbeiterin. Empfehlung: in
   den Bildern nachsehen und die Liste anpassen.
7. **Kein Schatten von Mütze und Schlüssel?** Empfehlung: ja, das spart Dreiecke in der Schattenkarte.
8. **Punks mit hohen Haaren:** Mütze trotzdem aufsetzen? Empfehlung: ja, bis ein Bild stört. In `mini` ist
   derzeit keiner Bäcker.
