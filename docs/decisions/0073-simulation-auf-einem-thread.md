# 0073 – Die Simulation rechnet auf einem Thread

- **Status:** vorgeschlagen
- **Datum:** 2026-12-31
- **Phase:** 4 (nachgetragen zu #249, Issue #263)
- **Bezug:** `docs/perf/m1.md`, Projektplan „Determinismus“, Regeln 5 und 7

## Kontext

`city_headless` baut `bevy_ecs` ohne das Feature `multi_threaded`, die Ansicht schaltet es
für das ganze Programm ein. Dieselbe Simulation lief deshalb je nach Programm anders: In
der Ansicht verteilte Bevy jeden Schedule-Lauf und das eine `par_iter_mut` auf mehrere
Threads. Ein Tick ist dafür zu klein. Das Verteilen kostete ein Vielfaches der Arbeit.
Die Ergebnisse waren gleich, nur die Laufzeit nicht.

Gemessen an den Tests zu den Betrieben, gebaut mit den Features der Ansicht: über 100 s
vorher, 18,5 s auf einem Thread.

## Entscheidung

- Der Schedule von `SimWorld` läuft immer mit `SingleThreadedExecutor`, unabhängig davon,
  welche Features das Programm einschaltet.
- In `city_sim` gibt es kein `par_iter`.
- Die Regeln zur Reihenfolge bleiben: Systeme lesen erst und führen dann nach stabiler ID
  zusammen. Sie schützen auch ohne Threads vor der Speicherreihenfolge von `bevy_ecs`.
- Mehrere Welten zugleich, etwa in Tests, laufen weiter parallel; jede für sich auf einem
  Thread. Die Ansicht selbst nutzt Bevys Threads wie bisher.

## Folgen

- Ansicht, Runner und Tests brauchen für denselben Lauf ähnlich viel Rechenzeit.
- Reicht ein Thread später nicht, ist zuerst weniger Arbeit je Tick der Weg. Verteilen
  lohnt sich erst bei Blöcken, die deutlich länger dauern als das Verteilen selbst, und
  braucht dann eine Messung mit den Features der Ansicht.
