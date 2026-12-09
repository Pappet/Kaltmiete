# 0001 – Workspace-Schnitt und Projektname

- **Status:** angenommen
- **Datum:** 2026-12-08
- **Phase:** 0

## Kontext

Der Projektplan beschreibt 13 Crates und eine Adapter-Crate pro
Navigations-Backend. Projektname und Crate-Präfix waren offen.

## Entscheidung

- Cargo-Workspace mit allen Crates unter `crates/`, Präfix `city_`
  (Empfehlung aus „Offene Entscheidungen“), Projekt- und Repository-Name
  „Kaltmiete“ (`github.com/Pappet/Kaltmiete`, privat).
- `city_nav_<backend>` wird erst angelegt, wenn der Navigations-Spike
  entschieden ist.
- Abhängigkeiten werden erst eingetragen, wenn sie im Code genutzt werden
  (Cargo warnt sonst über ungenutzte Abhängigkeiten). Der Ziel-Graph steht
  im Projektplan, Tabelle „Crates im Workspace“.
- `scripts/check-sim-deps.sh` setzt die Abhängigkeitsregel für
  `city_sim` und darunter in CI durch.

## Alternativen

- Endgültigen Namen vorab festlegen: verschiebt den Start ohne Not.
- Weniger Crates zu Beginn: würde die Abhängigkeitsregeln erst später
  prüfbar machen.

## Folgen

Das neutrale Präfix `city_` bleibt unabhängig vom Projektnamen. Ein
Umbenennen der Crates wäre eine mechanische Aufgabe und vor Phase 1 billig.
