# 0090 – Küchen und Bäder als Kulisse

- **Status:** vorgeschlagen, sechs Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 4 (Issue #274)
- **Ergänzt:** 0075 (Kulisse), 0083 (Vorlagen je Raumart)
- **Berührt:** 0055 (Möbelmodelle), 0085 (Lampen), 0086 (Küchenspüle)

## Kontext

Herd und Kühlschrank standen allein an der Wand, die Bäder waren bis auf Toilette und Dusche leer.
Props dafür gibt es. Die Posen der Möbel mit Funktion bleiben, wie sie sind: Sie gehen in die Wege
und damit in den Verlauf.

## Entscheidung

**1. Zwei Vorlagen in `content/decor/mini/kuechen_baeder.ron`,** eine für `living`, eine für `bath`. Die
Datei kommt vor `wohnungen.ron` dran: Die Küche wählt ihre Plätze am Herd zuerst.

| Ort | Immer | Je nach Wohnung |
| --- | --- | --- |
| neben dem Herd | Unterschrank | zweiter Unterschrank oder Mülleimer |
| über dem Herd | Hängeschrank | |
| auf den Unterschränken | | Kaffeemaschine oder Wasserkocher, Mikrowelle oder Einkaufstüte, Geschirr, Brot, Milch, Dosen, Kochlöffel |
| auf dem Herd | | Topf, Pfanne |
| an der Spüle | | Hängeschrank, Teller oder Kochlöffel auf der Abtropffläche |
| Bad | Waschtisch mit Spiegelschrank, Handtuch | Waschmaschine mit Waschmittel, Wäschekorb, Schränkchen mit Flaschen, Papierhalter, Papiervorrat, zweites Handtuch |

**2. Zwei neue Felder der Vorlagen:**

- `within` an einer Gruppe: höchstens so weit vom Möbel in `near`, sonst entfällt sie. Ohne das hing
  der Hängeschrank in drei Wohnungen bei der Wohnungstür, weil neben dem Herd ein Fenster ist, und
  der Mülleimer verdrängte Vorhänge.
- `only_homes` an einer Vorlage: nur in Wohnungen von Haushalten. Das Bad der Notunterkunft hat
  dieselbe Raumart, aber schon einen echten Wasserhahn.

**3. Fenster neben dem Herd** (B4, B6, C2): Der Hängeschrank hängt dort auf 1,78 statt 1,45 m, zum Teil
über dem Kühlschrank.

**4. Der Waschtisch im Bad ist nur Kulisse** (vorläufig, Frage 1). Er nutzt das Modell `faucet`. Als Möbel
wäre er eine zweite Wasserstelle je Wohnung, und der Verlauf änderte sich.

**5. Die Bruchbude bleibt karg** (vorläufig, Frage 2), von Hand in `a_flat_2.ron`: ein Unterschrank mit
Wasserkocher und zwei Dosen, Teller an der Spüle, im Bad Handtuch und Toilettenpapier auf dem Boden. Ein
Waschtisch fehlt dort, weil der Spieler ihn aus der Nähe sähe und nicht benutzen könnte.

**6. Neun Props sind vereinfacht,** Maße gleich bis auf 1 mm an der Kaffeemaschine:

| Prop | vorher | nachher |
| --- | ---: | ---: |
| `toilet_paper_holder` | 3 766 | 1 566 |
| `cooking_pot` | 2 872 | 992 |
| `plate_stack` | 2 792 | 850 |
| `hair_product_bottles` | 2 556 | 1 948 |
| `coffee_maker` | 2 516 | 1 446 |
| `tin_can` | 2 468 | 1 072 |
| `toilet_paper_pack` | 2 348 | 1 108 |
| `kettle` | 1 864 | 1 074 |
| `kitchen_bin` | 1 798 | 1 146 |

## Alternativen

- **Spüle, Herd und Kühlschrank zu einer Zeile zusammenrücken:** sähe am besten aus, braucht aber feste
  Posen in `mini.ron` für 13 Wohnungen und ändert die Wege in LOD 0. Deshalb Frage 3.
- **Waschtisch als eigener Objekttyp ohne Interaktion:** stünde in Zustand und Speicherstand und
  brächte gegenüber Kulisse nichts.
- **Den Mülleimer immer aufstellen:** Neben zwei Unterschränken ist bis zur Wohnungstür kein Platz, und
  unter dem Fenster nimmt er dem Vorhang den Platz.

## Folgen

- Hashes, Snapshots und Spielstände bleiben gleich. Die Prüfsumme des Contents ändert sich wie bei
  jeder Kulisse.
- Im Wohnzimmer rücken einige Stücke aus `wohnungen.ron`, vor allem Garderobe, Kommode und Pflanze. Kein
  Vorhang und kein Esstisch fällt weg.
- Unterschrank, Mülleimer und alles Stehende im Bad haben einen Körper. `lod0`, `autopilot_lod0` und
  `mini_rundgang` laufen mit unveränderten Grenzen durch.
- **Im Bad steht der Wäschekorb in der Reihe mit Toilette und Waschtisch.** Einzeln an der Wand belegte er in A4
  einen Platz, an dem ein Untätiger in LOD 0 steht, und `mini_lod0` riss die Grenze von einem Zehntel: 8 352
  statt 6 956 Ticks neben dem Standpunkt. Jetzt sind es so viele wie vorher. Der Spielraum ist klein, das trifft
  auch spätere Möbel in Bädern.
- Das Licht an Hänge- und Spiegelschrank geht mit dem Raumlicht (Notiz 0085). Anzeigen an Mikrowelle,
  Wasserkocher, Kaffeemaschine und Waschmaschine leuchten immer (Notiz 0055, Frage 2).
- **Dreiecke und Zeichenaufrufe,** gezählt unter Lavapipe um 12:00 Uhr, 640 × 400. Zeichenaufrufe stehen als
  deckend / Schatten / durchsichtig, nach dem Zusammenlegen zu Sammelaufrufen:

| | vorher | nachher |
| --- | ---: | ---: |
| Kulisse im Viertel, Stücke | 785 | 1 009 |
| Kulisse im Viertel, Dreiecke | 557 298 | 731 368 |
| davon in Wohnungen | 263 482 | 437 552 |
| Meshes / Materialien im Viertel | 2 987 / 687 | 3 461 / 744 |
| Übersicht über das Viertel | 31 / 72 / 50 | 31 / 72 / 78 |
| Küche in A1 | 18 / 72 / 4 | 18 / 72 / 6 |
| Bad in B4 | 25 / 60 / 13 | 25 / 60 / 14 |

  Mit den alten Modellen wären es 820 660 Dreiecke. Glas zeichnet Bevy einzeln, deshalb sind die Wasserstände
  an Kocher und Kaffeemaschine, der Drehteller der Mikrowelle und eine Flaschenkappe jetzt deckend. Die
  Bildrate auf einer Grafikkarte ist nicht gemessen.

## Fragen an Peter

Alles vorläufig, von der Sitzung entschieden:

1. **Waschtisch im Bad als reine Kulisse?** Empfehlung: ja, so lassen. Ohne ihn hängt der Spiegel über nichts.
   Ein echter wäre eine eigene Aufgabe mit neuen Hashes.
2. **Bruchbude ohne Waschtisch und fast leer?** Empfehlung: ja.
3. **Spüle getrennt von Herd und Kühlschrank?** Sie steht an der anderen Ecke des Raums. Empfehlung: erst
   ansehen; stört es, rücken wir die Möbel in einer eigenen Aufgabe zusammen.
4. **Hoher Hängeschrank in B4, B6 und C2?** Empfehlung: ja, sonst hätten diese Küchen keinen am Herd.
5. **Waschmaschine in 10 von 13 Bädern,** obwohl es einen Waschraum für alle gibt? Empfehlung: ja.
6. **Essen und Geschirr sind Kulisse,** man kann sie nicht nehmen (wie Notiz 0083, Frage 3). Empfehlung: ja.

## Nachtrag: Untätige stehen neben der Kulisse (2027-01-01)

In LOD 0 zieht die Navigation jeden auf ihr Netz. In LOD 2 zeigte die Ansicht Untätige am festen Standpunkt
(Notiz 0034), auch wenn dort ein Möbel steht: Jan stand im Waschtisch von B5, Mustafa in der Waschmaschine von
A6, Ingrid im Esstisch von B5.

**Entscheidung:** Die Ansicht rückt sie beim Zeichnen daneben. `SceneLayout::standpoint` nimmt den nächsten
Punkt im Raum, der vom Radius eines Bewohners (wie im Netz) und allen Grundflächen im Weg frei ist, Möbeln wie
Kulisse. Wege in LOD 2 beginnen und enden an diesem Punkt, damit beim Losgehen niemand springt.

- **Warum nicht in den Vorlagen:** Die kennen nur, wer in der Wohnung gemeldet ist. Besucher, von Hand Gestelltes,
  Möbel und Neueinzüge blieben offen, und die Plätze der Kulisse hingen an der Besetzung. Der Weg über die Ansicht
  gilt für jeden an jedem Ort und braucht keinen Content.
- **Kein Hash hängt daran:** Die Simulation rechnet weiter mit `standpoint_mm`. Geändert ist nur, was gezeigt wird.
- **Gemessen** für alle 2 280 Paare aus Bewohner und Ort (Seed 1). Zu nah heißt: näher als der Radius, mit dem das
  Netz von LOD 0 rechnet. Näher kommt auch dort niemand.

  | | vorher zu nah | davon mitten darin | jetzt |
  | --- | ---: | ---: | ---: |
  | Möbel mit Funktion | 177 | 107 | 0 |
  | Kulisse | 128 | 30 | 0 |

  Niemand steht weiter als 1,15 m neben seinem Standpunkt. Beim Wechsel in LOD 0 springen an einem Dienstag 91 statt
  116 Ruhende um mehr als 0,5 m.
- **`mini_lod0`:** unverändert 6 956 Ticks neben dem Standpunkt (9,3 %).
- **Test:** `city_scene/tests/mini_lod2_kulisse.rs`.
- Wer in LOD 2 geht, geht weiter in gerader Linie durch Möbel, wie bisher.
