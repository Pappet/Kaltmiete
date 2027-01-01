# 0102 – Fenster mit Rahmen

- **Status:** vorgeschlagen, drei Punkte festgelegt, der Rest vorläufig
- **Datum:** 2027-01-01
- **Phase:** 4
- **Ergänzt:** 0033 (Graubox), 0044 (Tageslicht), 0055 (Modelle für Möbel und Türblätter)
- **Berührt:** 0069 (Schichtmaterial), 0075 (Kulisse)

## Kontext

Fenster waren Löcher in der Wand mit einer bläulichen Scheibe. Türen haben dagegen seit Notiz 0055
Modelle.

**Festgelegt (Peter, 2027-01-01):** Die Fenster bekommen nach, was die Türen schon haben. „Löcher in der
Wand mit einer Scheibe“ reichen nicht.

Im Viertel `mini` sind es 119 Fenster. Die Bildzeit ist knapp, am knappsten im Treppenhaus.

## Entscheidung

**1. Fünf Modelle, je Ort eines** (vorläufig). Die Regel steht in
`models::windows::WindowKind`, der Content bleibt unverändert:

| Wo | Fenster | Öffnung |
| --- | --- | --- |
| Wohnungen, reihum | Altbau mit Kämpfer: zwei Flügel, darüber ein Oberlicht | 1,0 × 1,2 m |
| | Altbau mit Sprossen: außen rotbraun, innen creme | 1,0 × 1,2 m |
| | Kunststoff: ein schmaler fester Teil, ein breiter Flügel | 1,0 × 1,2 m |
| Treppenhäuser, Nebenräume von Betrieben, Notunterkunft | Stahlrahmen mit zwei Querstegen, ohne Griff | 1,0 × 1,2 m |
| breite Öffnungen in Räumen mit Öffnungszeiten | Schaufenster mit schmalem Metallrahmen wie die Ladentür | 1,5 × 1,6 m |

**Festgelegt (Peter, 2027-01-01):** Die drei Arten bleiben gemischt, jede Wohnung behält ihre eigene.

Alle Fenster einer Wohnung sind gleich. Die laufende Nummer der Wohnung wählt die Art, wie bei Böden
und Wänden (Notiz 0069). Es ist kein Zufall im Spiel und steht nicht im Spielstand.

**2. Die Scheibe bleibt die der Graubox.** Das Modell hat nur Rahmen, Griff, Fensterbank und Sims. So
kommt keine durchsichtige Fläche dazu, und Beschriftungen sind weiter durch Fenster zu lesen.

**3. Die Scheibe ist klarer** (festgelegt, Peter, 2027-01-01). Sie ist fast farblos statt blau und im Mittel nur
halb so dicht. Oben in der Ecke liegt ein heller Schein wie eine Spiegelung, von draußen stärker als
von drinnen. Er steckt in den Farben der Ecken und kostet kein Dreieck.

**4. Außen und innen sind getrennte Teile**, die sich an der Wandlinie berühren. Die äußere Hälfte liegt
im Licht von draußen, die innere in dem ihres Raums, wie bei den Zargen. Außen und innen dürfen so
auch verschiedene Farben haben.

**5. Zusammengefasst** je Gebäude, Stockwerk und Material, wie Möbel und Kulisse. Der
Stockwerk-Schnitt wirkt wie bei den Türen. Flächen an der Laibung und zwischen den beiden Hälften
sieht niemand, sie fallen beim Start weg.

**6. Die Rahmen altern wie die Türen** (Notiz 0069, Punkt 10). Jede Ecke trägt die Nummer ihres
Fensters, der Zustand ist der der Türen mal dem Faktor der Wohnung. In der Bruchbude sehen sie also
schlechter aus. Lack wird rissig und schmutzig, Stahl rostet, auf dem Sims wächst etwas Moos. Simulation
und Spielstand kennen keinen Zustand von Fenstern.

**7. Bänke** ragen innen 3 cm und außen 4 cm vor die Wand und haben keinen Kollider. Steht dort ein
Möbel oder Kulisse, endet die Bank bündig mit der Wand. Vorhänge zählen nicht: Ihr Stoff hängt 4 cm vor
der Wand, also vor der Bank.

**8. Schatten** wirft je Leiste ein Rechteck auf der Wandlinie, zwei Dreiecke. Auf dem Boden zeichnet
sich das Fensterkreuz ab.

**9. Ohne GLB** oder mit `--kaesten` stehen dieselben Leisten als Quader in der Öffnung, einfarbig und
im selben Licht. Der Start meldet, was fehlt oder nicht passt.

**10. Nur Ansicht.** Kollider, Wege, Fadenkreuz und der Tageslichtanteil (Notiz 0044) rechnen wie vorher
mit der ganzen Öffnung. Der Rahmen nimmt dem Raum also kein Himmelslicht, nur Sonnenflecken werden
kleiner. Hashes und Snapshots bleiben gleich.

Die Modelle stehen nicht in `content/decor/props.ron`, `measure-props.py` lässt sie aus wie die
Türblätter. Die Prüfsumme des Contents bleibt damit gleich, ältere Spielstände laden ohne Hinweis.

## Alternativen

- **Art im Content nennen:** Das änderte die Prüfsumme. Ort und Öffnung sagen schon alles.
- **Scheibe im Modell wie bei der Ladentür:** Das wären 119 eigene oder je Stockwerk neue
  durchsichtige Meshes und doppeltes Glas, solange die Graubox ihre behält.
- **Echte Spiegelung des Himmels:** bräuchte eine Umgebungskarte oder einen eigenen Shader.
- **Modelle werfen ihren Schatten selbst:** zwei Stufen der Schattenkarte mal alle Dreiecke.

## Folgen

Dreiecke und Meshes im Sichtkegel der Kamera, an den Blickpunkten von `--messen` mit allen Modellen und
Arbeitslicht, gezählt in Bevys Sichtbarkeitslisten:

| Szene | vorher | nachher | davon Fenster |
| --- | ---: | ---: | ---: |
| Treppenhaus | 549 246 / 1 209 | 562 332 / 1 272 | 13 086 / 63 |
| Bäckerei | 377 544 / 922 | 382 348 / 945 | 4 804 / 23 |
| Übersicht | 1 051 902 / 3 006 | 1 074 301 / 3 105 | 22 399 / 99 |

Die Schattenkarte zeichnet für Fenster höchstens 2 808 Dreiecke mehr, beide Stufen zusammen. Die Zahl der
durchsichtigen Flächen bleibt gleich.

- Fenster lassen sich nicht öffnen. Lüften wäre eine eigene Aufgabe.
- Abgeplatzter Lack zeigt kein Holz: Die Auflage dafür zeigt blankes Eisen, und acht Auflagen sind das
  Höchste. Nur die Wetterschenkel sind blankes Holz.
- Im Raumlicht ist alles flach. Innen ist der Flügel deshalb heller als der Blendrahmen, sonst
  verschwömmen beide.
- `--messen` nennt Fenster noch nicht in einer eigenen Zeile, und ein fehlendes Modell hält das Gate
  nicht auf.
- Die Bildrate auf einer Grafikkarte ist nicht gemessen.

## Fragen an Peter

Beide beantwortet am 2027-01-01:

1. **Drei Arten gemischt je Wohnung oder je Haus eine?** Festgelegt (Peter, 2027-01-01): gemischt lassen.
2. **Passen Farben und Scheibe?** Festgelegt (Peter, 2027-01-01): so lassen. Das sind grau-beige für die
   Kämpferfenster, rotbraun für die Sprossenfenster, vergilbtes Weiß für Kunststoff, stumpfes Grün für
   Treppenhäuser und die fast farblose Scheibe.
