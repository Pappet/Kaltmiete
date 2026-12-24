# 0013 – Aufbruch zur Schicht

- **Status:** vorgeschlagen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Issue #32)
- **Ergänzt durch:** 0015 (Puffer 65 min, mit dem Wecker beginnt die
  Morgenroutine), 0053 (Vorrang für Dringendes in der Stunde vor dem Aufbruch)

## Kontext

Nach #30 (Notiz 0012) brachen Beschäftigte pünktlich zu Schichtbeginn auf. Weil
Pflichtdruck erst im harten Arbeitsblock zählt (Notiz 0007), kamen sie aber um
die Wegzeit zu spät an.

Gemessen über Seeds 1–3 und Tage 0–8, Ankunft an der ersten
Pflicht-Interaktion in Minuten nach Beginn des Arbeitsblocks:

| Rolle | Median | p90 | Max | > 15 min |
|---|---|---|---|---|
| Bäcker | 6 | 10 | 12 | 0 von 54 |
| Verkäufer | 7 | 9 | 15 | 0 von 48 |
| Pendler | 22 | 24 | 45 | 231 von 231 |

Der Pflichtdruck allein früher zu setzen reichte nicht. Danach lag der Median
bei −5, aber 22 Pendler kamen noch mehr als 15 Minuten zu spät, bis zu 34.
Der Trace zeigte die Ursache: Ein hungriger Pendler beginnt kurz vor dem
Aufbruch zu kochen. Trotz harter Strafe (60) ist das mit wenigen Punkten der
einzige positive Kandidat, und laufende Interaktionen werden nicht
unterbrochen.

## Entscheidung

**Aufbruch.** Jeder Beschäftigte hat in der Bewertung einen Aufbruch zur
nächsten Schicht:

```
Aufbruch = nächster Schichtbeginn − Weg vom aktuellen Ort zum Arbeitsplatz − 5 min
```

Die 5 Minuten sind `DUTY_LEAD_TICKS`. Ohne Rolle, Arbeitsplatz, Weg oder
kommende Schicht gibt es keinen Aufbruch.

**Pflichtdruck ab dem Aufbruch.** Ab dem Aufbruch zählt der Pflichtdruck wie in
der ersten Minute des Arbeitsblocks (`duty_urgency(Some(0))`). Die
Pflicht-Interaktion bekommt dann keine Planstrafe: Der Weg beginnt noch in der
Morgenroutine, die Pflicht-Tags nicht erlaubt.

**Weckung zum Aufbruch.** Untätige wachen spätestens zum Aufbruch auf, wie
sonst zum Blockwechsel. Der neue Auslöser `DecisionTrigger::ShiftDeparture`
steht im Entscheidungsprotokoll.

**Nichts läuft über den Aufbruch hinaus.** Eine Interaktion, die mit Weg und
Höchstdauer erst nach dem Aufbruch enden könnte, wird gar nicht angeboten.
Ohne bekannten Weg zählt der Schichtbeginn. Ausgenommen sind:

- Pflicht-Interaktionen;
- Interaktionen mit Wecker (Notiz 0012), die ohnehin rechtzeitig enden.

Damit wird aus der harten Strafe für die Schichtgrenze aus Notiz 0012 ein
Ausschluss, und die Grenze liegt beim Aufbruch statt beim Schichtbeginn. Die
Strafe bleibt nur für Schlaf mit weniger als 60 Minuten bis zum Wecken.

**Wecker früher.** `WAKE_BUFFER_TICKS` steigt von 30 auf 50 Minuten: 5 Minuten
Vorlauf und bis zu 45 Minuten für Bad und Frühstück. Mit 30 Minuten blieben nach
dem Aufstehen nur 25 Minuten bis zum Aufbruch. Wie viel davon nutzbar ist,
bestimmt aber der Tagesplan (siehe Folgen).

## Alternativen

- **Nur den Pflichtdruck früher setzen:** reicht nicht, siehe Kontext.
- **Höhere Strafe statt Ausschluss:** verschiebt die Schwelle nur. Bei
  dringendem Hunger gewinnt jede endliche Strafe irgendwann.
- **Pendelblock im Tagesplan:** Der Plan entsteht rein aus Seed, ID, Tag und
  Rolle und kennt keine Wege. Dafür müsste die Planerzeugung die Welt kennen.
  Der Aufbruch in der Bewertung braucht das nicht.
- **Laufende Interaktionen unterbrechen:** weiterhin der allgemeine Weg, aber
  zu groß für M1 (Notiz 0012).

## Folgen

- Messung nach der Änderung (gleiche Seeds und Tage):

  | Rolle | Median | p90 | Max | > 15 min |
  |---|---|---|---|---|
  | Bäcker | −5 | −4 | 2 | 0 von 54 |
  | Verkäufer | −5 | −3 | 0 | 0 von 48 |
  | Pendler | −5 | −5 | −1 | 0 von 231 |

  `employees_reach_their_shift_and_still_sleep` prüft jetzt die Ankunft:
  höchstens 15 Minuten nach Schichtbeginn, Seeds 1–3, Tage 0–7.
- Mittelwerte der Bedürfnisse über 8 Tage (alle 30 Minuten, 3 Seeds), `main` →
  diese Änderung:
  - Bäcker und Verkäufer: unverändert oder besser (z. B. Hunger 39,0 → 40,8 und
    41,2 → 45,4).
  - Pendler: hungriger (Hunger 41,9 → 33,0). Ein Trace (Seed 1) zeigt den
    Grund: Die Morgenroutine im Plan beginnt etwa 60 Minuten vor dem
    Arbeitsblock. Der Wecker klingelt bei Pendlern schon vorher, im harten
    Schlafblock, wo Bad und Essen die harte Strafe kosten; der Pendler wartet
    dort etwa 13 Minuten untätig. Bis zum Aufbruch bleiben dann gut 30 Minuten
    Morgenroutine, und Kochen (bis 30 min) passt kaum. Vorher kochten Pendler
    oft noch und brachen verspätet auf. Ein größerer Puffer (65 min) ändert
    daran nichts. Abhilfe wäre eine Morgenroutine, die bei langem Weg früher
    beginnt; dafür müsste der Tagesplan den Weg kennen. **Gelöst in #37
    (Notiz 0015)** ohne den Plan: Mit dem Wecker beginnt die Morgenroutine.
- Der Ausschluss rechnet mit dem Aufbruch vom aktuellen Ort, nicht vom Ort des
  Kandidaten. Wer kurz vor dem Aufbruch an einen Ort geht, der weiter vom
  Arbeitsplatz entfernt ist, kann deshalb noch zu spät kommen. Im
  Mini-Viertel kommt das nicht vor; der Abnahmetest würde es zeigen.
- Der Aufbruch kostet je Entscheidung eines Beschäftigten eine zusätzliche
  Wegsuche (vom aktuellen Ort zum Arbeitsplatz).
- Kurz vor dem Aufbruch bleiben Beschäftigte untätig, wenn nichts Kurzes mehr
  passt. Das ist gewollt; sie werden zum Aufbruch geweckt.
