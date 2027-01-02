# 0087 – Die Tram im Bild

- **Status:** vorgeschlagen, drei Punkte festgelegt, acht vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 4 (M4, Issue #300)
- **Bezug:** 0034 (Brücke), 0037 (Körper in LOD 0), 0041 (First-Person), 0068 (Türen), 0074 (Laden im
  Spiel), 0075 (Kulisse, dichter Rand), 0080 (Auszug mit Koffer)

## Kontext

Wer zur Arbeit fährt, verschwand an der Haltestelle und erschien dort am Nachmittag aus dem Nichts. Auf der
Straße fuhr nie etwas. In der Simulation ist die Tram eine Kante mit fester Fahrzeit: 15 Minuten zur
Arbeit und zum Handwerksbetrieb, 20 zum Großhandel.

## Entscheidung

**Festgelegt (Peter, 2026-12-31):** Die Tram fährt sichtbar ein, hält an der Haltestelle, und Leute
steigen ein und aus. An den Straßenenden bleibt eine Lücke für sie, durch die der Spieler nicht kommt.

Alles Weitere ist vorläufig.

**1. Nur Bild.** Die Simulation bleibt, wie sie ist. `city_view::tram` liest ihren Zustand und stellt Wagen
und Fahrgäste dazu. Strecke, Halt und Fahrplan stehen in `content/decor/mini/tram.ron`.

**2. Ein Fahrplan im Raster von fünf Minuten.** Die Lage der Tram ist eine reine Funktion der Spielzeit: Sie
hält immer zur vollen fünften Minute, steht 90 Spielsekunden und ist weniger als fünf Minuten auf der
Straße. Zwei zugleich gibt es nie. Ob an einer Stelle des Rasters eine fährt, sagt

- der Fahrplan: im Berufsverkehr (07:00–08:45 und 16:00–17:15) alle zehn Minuten, sonst von 05:00 bis
  Mitternacht alle 40, **festgelegt (Peter, 2027-01-01)**. Vorher war es doppelt so oft, bei 1× alle 20 und 80 Sekunden.
  Das wirkte zu dicht;
- jemand, der sonst nicht wegkäme: Dann fährt sie außer der Reihe.

**3. Fahrgäste aus dem Zustand.** Solange jemand auf der Kante ist, kennt der Zustand Abfahrt und Ankunft, bei
der Rückkehr also 15 Minuten vorher.

- **Abfahrt:** Wer die Haltestelle erreicht, wartet an seinem Platz sichtbar auf die nächste Tram und steigt ein.
  Für die Simulation ist er schon unterwegs.
- **Ankunft:** Er steigt aus der letzten Tram, mit der er es rechtzeitig schafft, geht an seinen Platz und steht dort,
  wenn seine Kante endet. Dort übernimmt die Simulation ohne Sprung.

Nach dem Laden, einem Zeitsprung oder einem Wechsel des Tempos stimmt deshalb alles sofort. Die Ausnahme sind
Ausgezogene (Notiz 0080): Der Zustand vergisst sie, sobald sie die Haltestelle erreichen. Die Ansicht merkt
sie sich bis zur nächsten Tram; wer genau dann lädt, sieht sie nicht mehr warten.

**4. Niemand wird überfahren, und die Tram bremst für niemanden.** Bremste sie, hinge ihre Lage davon ab,
was vorher im Bild war, und Aussteigende kämen zu spät.

- **Spieler:** Was die Tram in der nächsten Echtsekunde belegt, ist für ihn gesperrt. Steht er darin, schiebt sie ihn
  mit 4,5 m/s zur nächsten Seite, an der Platz ist, neben einem parkenden Auto also hinüber auf die andere. An der
  stehenden Tram gleitet er entlang wie an einer Wand. Erscheint sie ohne Vorlauf über ihm, nach dem Laden oder nach
  120×, steht er im nächsten Schritt daneben. Gemessen wird gegen die echten Kollider: ein Test stellt ihn an
  jede Stelle der Fahrbahn, stehend und rennend, bei 1×, 5× und 20×.
- **Bewohner:** Die Simulation rechnet sie ohne Tram. Wer hinüberwill, bleibt im Bild vor dem Gleis stehen, wenn
  die Tram in den nächsten 75 Ticks (2,5 s bei 1×) kommt, und geht seinen Weg danach schneller nach. Wer im Gleis
  steht, tritt zur Seite und danach zurück. In der Simulation ist er solange einige Schritte weiter.
  Das kommt täglich vor: Die Flaschensammlerin (Notiz 0081) sucht an drei Stellen mitten im Gleis.
- **Der Halt liegt neben dem Übergang** bei x = 55. So geht niemand durch die stehende Tram.

**5. Straßenenden.** Die mittlere Schranke ist weg. In der Lücke von 2,90 m liegt Trittschutz im Gleis
(`street/track_guard`). Dafür hat die Kulisse einen neuen Eintrag, `Barred`: flach wie `OnFloor`, aber im Weg
wie ein Möbel, in Kollidern bis 2,20 m und in der Navigation. `strasse_ist_dicht` prüft ihn unverändert mit.

**6. Woher sie kommt.** Hinter den Schranken ist leere Wiese, dort erschiene der Wagen vor aller Augen. An beiden Enden
steht deshalb ein Stück Stadtbahn-Viadukt (`street/viaduct_portal`). Eine schwarze Fläche im Bogen verdeckt
die Tram, bis sie hindurchfährt. Das Viadukt steht außerhalb des Viertels und hat keinen Kollider.

**7. Zeitstufen.** Bis 20× fährt sie wie bei 1×. Bei 120× und „Max“ fährt keine, und Fahrgäste verschwinden wie
bisher: Eine Fahrt dauerte dort zehn Bilder und blitzte nur auf.

**8. Modell.** Die Türen des Modells sitzen in Fahrtrichtung links. Die Ansicht spiegelt es, damit sie zur
Haltestelle zeigen. Die Türen sind Teil des Wagens; offen zeigt eine Fläche davor den Innenraum.

**9. Licht.** Scheinwerfer, Zielanzeige, Rücklichter und Innenraum gehen mit den Straßenlaternen an und aus, auf
demselben Weg (Notiz 0085). Licht auf die Fahrbahn werfen sie nicht.

## Alternativen

- **Fahrplan in der Simulation:** Alle warteten auf die nächste Bahn, Arbeitswege und Hashes änderten sich. Erst wenn
  das Bild nicht reicht.
- **Je Fahrgast eine eigene Tram zur passenden Zeit:** Morgens lägen Fahrten zwei Minuten auseinander. Zusammengelegt
  hinge die Lage einer Tram von Leuten ab, die der Zustand schon vergessen hat.
- **Die Tram hält vor einem Hindernis:** siehe Punkt 4.
- **Ein bewegter Kollider für den Spieler:** Der Läufer rechnet nur gegen Ruhendes. Ein Wagen mit 9 m/s stünde von einem
  Schritt zum nächsten 14 cm tief in ihm.
- **Eine Schranke, die sich öffnet:** Festgelegt ist eine Lücke.

## Folgen

- Hashes und Snapshots bleiben gleich.
- Abgefahrene sind bis zu sechs Spielminuten länger zu sehen als in der Simulation, Ankommende bis zu sieben früher.
  Die Zähler im Wertefeld folgen dem Bild.
- Die Prüfsumme des Contents ändert sich (Notiz 0051).
- Der südliche Bock der kleinen Baustelle stand im Gleis und ist einen Meter nach Norden gerückt.
- Der Spieler fährt nicht mit. Im Autopilot verschwindet er wie bisher, falls er einmal fährt.
- Die Tram verdeckt Namensschilder, aber nicht den Strahl des Fadenkreuzes. Möbel dahinter sind ohnehin außer Reichweite.

- Kosten, gezählt beim Start. Die Zahl der Meshes ist die Obergrenze der Zeichenaufrufe, denn Bevy fasst
  Gleiches zusammen:

| | Dreiecke | Meshes | Dreiecke nur für Schatten |
| --- | ---: | ---: | ---: |
| Kulisse vorher (main mit #301) | 214 722 | 392 | 83 010 |
| Kulisse nachher, zwei Matten statt zwei Schranken | 214 546 | 394 | 82 914 |
| Wagen, nur solange er fährt | 3 256 | 14 | } 3 764 in 3 Meshes |
| Beide Viadukte | 1 336 | 10 | } |
| Schienen | 72 | 1 | – |
| Offene Türen, nur am Halt | 6 | 3 | – |
| **Mehr als vorher, höchstens** | **4 494** | **30** | **3 668** |

  Mit den Wohnungen (#305) und Lampen (#310) hat die Kulisse inzwischen 451 260 Dreiecke; der Zuwachs durch die Tram
  bleibt derselbe. Die Bildrate auf einer Grafikkarte ist nicht gemessen.

### Geprüft durch Tests

- `tram/line.rs`: Bewegung ohne Ruck, Halt, Abstand zweier Fahrten, Fahrplan.
- `tram/tests.rs`: alle zwölf Fahrgäste morgens und am Nachmittag bei 5× und 20×, eine Fahrt bei 1× mit Körpern in LOD 0,
  Zustand genügt, kein Bild bei 120×, Auszug mit Koffer, Bewohner quer über das Gleis zu jedem Zeitpunkt einer
  Fahrt, die Flaschensammlerin am Morgen und am Nachmittag, Spieler an jeder Stelle der Fahrbahn.
- `reload/tests.rs`: Laden, während die Tram hält.
- `city_graybox/tests/outdoor_rim.rs`: Straßenenden bleiben dicht.

## Vorläufig, Fragen an Peter

Gebaut ist jeweils die Empfehlung.

1. Beantwortet, siehe Punkt 2.
2. **Wer wegfährt, wartet im Bild bis zu 17 Sekunden (1×, an einem Dienstag gemessen),** obwohl er für die Simulation schon fährt?
3. **Wer ankommt, steht danach bis zu 22 Sekunden (1×, ebenso) an der Haltestelle,** ehe er heimgeht? Kürzer ginge es nur mit
   mehr Fahrten oder einem Fahrplan in der Simulation.
4. **Die Tram schiebt den Spieler aus dem Gleis,** statt zu bremsen?
5. **Viadukt an beiden Straßenenden?** Ohne erscheint die Tram auf der Wiese.
6. **Gelber Trittschutz als Sperre in der Lücke?** Der Spieler stößt dort an nichts Sichtbares.
7. **Bei 120× keine Tram?**
8. **Der Halt liegt westlich des Übergangs,** die Wartehäuschen stehen östlich davon?
9. **Eingestiegen wird von der Fahrbahn aus,** ohne Haltestelleninsel?
