# 0052 – Nacharbeiten zu Kühlschrank, Ruf und Freigabe

- **Status:** vorgeschlagen, ein Punkt festgelegt, zwei vorläufig
- **Datum:** 2026-12-23
- **Phase:** 2 (Issues #94, #99, #100; Folgen von #49 und #51)
- **Ergänzt:** 0024 (Umkehr nach einem erledigten Ruf), 0025 (Kühlschrank),
  0026 (Freigabe, Kennzahlen, Sonntagsschicht)

## Kontext

Drei Befunde aus den Notizen 0025 und 0026:

- **#94:** `food.eat`, `pantry.store` und `pantry.take` teilten sich den
  einzigen Slot des Kühlschranks. Isst ein Mitglied, bricht der Brotkauf
  eines anderen nach dem Bezahlen mit Malus ab.
- **#99:** Ein angenommener Ruf wurde immer angetreten, auch wenn die Kundin
  inzwischen an der anderen Theke bedient war. Der Bäcker wartete dann
  10 Minuten allein und brach mit „Mitakteur fehlt“ ab.
- **#100:** Eine Pflicht, die im Halten beginnt, lief nach der Freigabe bis
  zum gehaltenen Blockende weiter. Dazu kamen Testlücken, zwei ungenaue
  Kennzahlen und die Laufzeit.

Gemessen ist mit `mini_7_tage` über die Seeds 1–36, vorher (main 4d7780c) und
nachher.

## Entscheidung

**1. Zweiter Slot am Kühlschrank (#94).**

- `pantry.store` und `pantry.take` nutzen den neuen Slot `shelf`, gegessen
  wird weiter an `use`. Das ist reiner Content.
- Das gilt damit auch für den Wocheneinkauf, die Tafel und das Kochen.
- Kommt jemand hungrig heim und der Essplatz ist belegt, räumt er das Brot
  ein (zweiter Zweig im `FirstOf`) und isst später.
- *Vorläufig, Frage an Peter:* `shelf` liegt an derselben Stelle wie `use`.
  In LOD 0 stehen zwei Personen dort bis zu 60 Sekunden ineinander. Seitlich
  versetzt (0,3 bis 0,6 m) rückt die automatische Möblierung 14 Herde um 20
  bis 30 cm.

**2. Umkehr nach einem erledigten Ruf (#99).** Ändert die verworfene
Alternative „Rufende Arbeit abbrechen, wenn sich die Schlange leert“ aus
Notiz 0024.

- Verlässt das letzte Mitglied die Schlange, bricht das gerufene Personal
  seinen Weg oder sein Warten am Slot im selben Tick ab
  (`queues::recall_unneeded_staff`).
- Steht noch jemand an oder wartet am Objekt schon jemand, bleibt es.
- Der Grund ist `AbortReason::CallWithdrawn` („Ruf erledigt“), ohne Malus.
- Ein eigener Auslöser ist nicht nötig: Das Verlassen der Schlange markiert
  den Ort. Der Ereignissprung bekommt keinen neuen Term.
- *Vorläufig, Frage an Peter:* sofort umkehren, ohne einen Moment auf weitere
  Kundschaft zu warten.

Warum die Neubewertung: Notiz 0024 nahm an, `partner_wait` begrenze den
Schaden. Mit zwei Theken (O8) kam der Fall aber in 28 von 36 Läufen vor.

**3. Freigabe beendet die laufende Pflicht (#100, Punkt 1).**

- `release_holds` kürzt eine laufende Pflicht-Interaktion auf das neue
  Planende, frühestens auf den nächsten Tick.
- Sie endet regulär mit Abschlusseffekten, wie jede Pflicht am Feierabend
  (Notiz 0016).
- Essen, Toilette und die Kasse (Mehrpersonen-Interaktion) bleiben unberührt.

**4. Kennzahlen (#100, Punkt 4).**

- `ladenschluss_abbrueche` heißt `ladenschluss_gekehrt`. Echte Abbrüche
  stehen in `abbrueche` unter „Laden schließt“.
- `restkunden_max_min` misst nach dem Schluss jede Minute.

**5. Laufzeit (#100, Punkt 5).** `next_due_tick` liest den gepflegten
`BusinessSchedule`, statt den nächsten Termin über alle Betriebe zu suchen.
Ein `debug_assert` vergleicht beide.

**6. Sonntagsschicht (#100, Punkt 2): nicht geändert.**
**Festgelegt (Peter, 2027-01-01):** Der Bäcker arbeitet weiter sonntags, auch wenn der Laden zu ist.

- Der Anlass (Seed 27, 90 %) besteht nicht mehr: Über 72 Sonntagsschichten
  liegt der Anteil bei mindestens 97 %, im Mittel bei 99 %.
- Die Schicht hat einen Zweck. Die Laufkundschaft leert die Auslagen am
  Samstag um 23:00, und sonntags backen die Bäcker nach: 1623 Stück über
  36 Läufe, gegen rund 2000 an einem Werktag. Am Montag sind die Auslagen
  dadurch zu Beginn voll.

## Alternativen

- **Im `FirstOf` auf den Kühlschrank warten (#94).** Nicht gebaut: ein neuer
  Wartezustand in der Ausführung, und wer Brot bringt, stünde bis zu
  12 Minuten neben dem Essenden.
- **Ware in der Wohnung ablegen (#94).** Hängt an losen Gegenständen (#79).
- **Ruf je Schlange statt je Theke (#99).** Nicht gebaut: Der zweite Bäcker
  würde weiterhin gerufen, während der erste kassiert. Die Umkehr bräuchte es
  trotzdem.
- **Ganz ohne Unterbrechung des Backens (#99).** Dafür müsste der Ruf
  schätzen, wann die erste Theke frei wird. Offen.

## Folgen

| Seeds 1–36 | vorher | nachher |
| --- | --- | --- |
| Brotkauf bricht nach dem Bezahlen ab | 3 von 254 | 0 von 272 |
| „Mitakteur fehlt“ | 69 in 28 Seeds | 0 |
| Leerlauf allein an der Theke | 690 min | 0 min |
| „Ruf erledigt“ | – | 74 in 32 Seeds, je rund 33 s Weg |
| Pflicht läuft nach der Freigabe weiter | 71 (312 min) | 1 (26 min) |
| `restkunden_max_min`, höchster Wert | 11 | 2 |
| kleinster Schichtanteil der Bäcker | 96 % | 94 % |
| Verstöße gegen Erwartungen | 0 | 0 |

- Mit dem Slot allein auf den Seeds 37–108: Brotkauf 2 von 445 auf 0 von 460,
  abgebrochene Wocheneinkäufe 2 auf 0.
- Schlaf (14,69 h) und Mahlzeiten (1,96 auf 1,97) je Tag bleiben gleich.
- `last_300 --perf ticks` mit Punkt 5 allein: Median 20,2 s auf 17,1 s,
  bitgleich.
- **Der Abbruch der Arbeit bleibt.** Der Ruf unterbricht das Backen
  weiterhin (672 auf 643 Fälle); weg ist nur das vergebliche Warten.
- **Offen: Einräumen zu zweit.** Kommen zwei Mitglieder innerhalb einer
  Minute mit Ware heim, kann der zweite noch abbrechen. Auf 108 Seeds kam das
  nicht vor.
- **Offen: Pflicht nach Schichtende.** Wer kurz vor Feierabend zur Theke
  losgeht und danach ankommt, bedient ungeklemmt weiter (im verbliebenen Fall
  26 min). Das gab es vorher auch. Es kommt am normalen Schichtende vor und,
  wenn die Freigabe jemanden unterwegs trifft.
- **`Closing` über Mitternacht** ist mit dem heutigen Content nicht
  erreichbar: Arbeitsblöcke enden spätestens um 23:30, die Geduld reicht
  höchstens 20 Minuten. Der Test stellt den Fall her.
