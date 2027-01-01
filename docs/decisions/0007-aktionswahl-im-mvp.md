# 0007 – Aktionswahl (Utility-AI) im MVP

- **Status:** angenommen
- **Datum:** 2026-12-13
- **Phase:** 1 (M1, Aufgabe 1.7, Issue #10)
- **Ergänzt durch:** 0022 (Morgenbonus, kritischer Durst geht vor), 0046 (Pflicht
  über die eigene Rolle), 0048 (Werte in `balance.ron`), 0053 (Vorrang und
  Wiedervorlage vor der Schicht), 0067 (Freizeit der Untätigen); weitere unter Folgen

## Kontext

Der Projektplan gibt die Score-Formel und die Auswahl „gewichtete Zufallswahl
unter den besten drei“ vor, aber keine Zahlen. Außerdem entsteht die
Aktionswahl vor der abstrakten Bewegung (#11) und vor den Reservierungen (#12).

## Entscheidung

- **Konstanten** (in `city_sim::ai`, später ggf. nach RON):
  Wegkosten 0,2 pro Spielminute; Planabweichung 60 (hart), 20 (weich),
  5 (offen), wenn kein Tag der Interaktion im aktiven Block erlaubt ist.
  Persönlichkeitsgewichte 1 ± 0,2–0,4 je nach Bedürfnis; Vorlieben in M1 nur
  über Sparsamkeit (selbst kochen statt kaufen, ±5).
  *Nachtrag:* Die Zahlen stehen seit Notiz 0048 in `balance.ron`, Abschnitt
  `decision`. Die Persönlichkeitsgewichte bleiben im Code.
- **Auswahl:** höchstens drei Kandidaten mit positivem Score und mindestens
  50 % des besten Scores, gewichtet nach Score, genau ein Wurf aus `AgentRng`.
  Ohne Kandidaten wartet der Agent 10–60 Minuten, höchstens bis zum nächsten
  Planblock-Wechsel.
- **Pflichtdruck** zählt nur für Interaktionen mit einem `duty_tag` der eigenen
  Rolle an Orten, an denen der Agent Personal ist (Arbeitsplatz und dessen
  Einheit, `staff_access`).
  *Nachtrag:* Seit Notiz 0046 (#79) zählt auch ein Task, der mit `HasRole` die
  eigene Rolle verlangt, an jedem Ort.
- **Öffnungszeiten** werden am Ziel zum Ankunftszeitpunkt (jetzt + Wegzeit)
  geprüft, unterwegs nur die statischen Zugangsregeln.
- **Übergang bis #11/#12:** Ziele im aktuellen Raum startet die Aktionswahl
  sofort über den Interaktionsvertrag. Für entfernte Ziele hält `ChosenTask`
  die Wahl fest; der Agent entscheidet nach der geschätzten Wegzeit neu.
  Belegt ein Agent mit kleinerer ID im selben Tick den Slot, wählt der andere
  im Folgetick neu.
  *Nachtrag:* Den Reiseteil ersetzt #11 (Notiz 0008). Seit #12 gewinnt im
  selben Tick die früheste Ankunft, die ID nur bei Gleichstand (Notiz 0009).
- **`DecisionLog`** ist eine Komponente an jedem Agenten, wird nur bei
  `DecisionLogging(true)` gefüllt und geht weder in den Hash noch in den
  Speicherstand. `Personality`, `Location`, `KnownPlaces` und `ChosenTask`
  gehören zum Zustand und gehen in den Hash.
- **Persönlichkeit** kommt aus einem eigenen Zufallsstrom (Seed ⊕ Konstante),
  damit sie den `AgentRng` nicht verbraucht.

## Alternativen

- Reine Gewichtung der besten drei ohne Mindestanteil: Ein knapp positiver
  dritter Platz gewinnt dann regelmäßig, etwa Fernsehen bei großem Hunger.
- Planblock-Tags als harter Filter: Ein verhungernder Agent würde dann im
  Schlafblock nie essen. Die Formel sieht eine Strafe vor, keinen Filter.
- Bewegung schon in #10 „teleportieren“: Das hätte #11 vorweggenommen,
  ohne dessen Abbruch- und Ereignislogik.

## Folgen

- Die Zahlen sind Startwerte und werden mit dem Kennzahlen-Report (1.11) und
  den Szenario-Erwartungen nachjustiert.
- #11 ersetzt den Zweig „entferntes Ziel“ durch echte Reisen und setzt
  `Location` bei Ankunft; #12 ersetzt die Konfliktauflösung durch Reservierungen.
- Notiz 0012 ergänzt die Planstrafe um die Schichtgrenze: Was über den
  nächsten Schichtbeginn hinaus laufen könnte, kostet die harte Strafe.
- Notiz 0013 lässt den Pflichtdruck schon zum Aufbruch zählen (Schichtbeginn
  minus Weg und 5 min) und bietet nichts an, was über den Aufbruch hinaus
  liefe.
- Notiz 0014 gibt Schlaf in harten Schlaf- und Nachtblöcken einen Planbonus
  und lässt ihn am Ende der Schlafenszeit enden.
- Notiz 0015 lässt die Morgenroutine mit dem Wecker beginnen, auch wenn der
  Schlafblock im Plan noch läuft.
- Notiz 0016 ergänzt den Weckreiz (`wake_below`), erlaubt nachts und bei der
  Arbeit Toilette und Wasser und lässt Pflichten mit dem Arbeitsblock enden.
- Notiz 0017 bietet nur Interaktionen mit Anlass an: Ein Hauptbedürfnis der
  Interaktion muss spürbar sein (Dringlichkeit mindestens 0,1).
- Notiz 0030 (#65) zählt je Task nur die beste Instanz, bevor die besten
  drei gewählt werden (Schlüssel Task-ID und Ruf; bei gleichem Score die
  kleinste `ObjectId`). Gleiche Objekte bekommen damit kein zusätzliches
  Los mehr. `Decision::considered` bleibt die Zahl vor dem Zusammenfassen.
