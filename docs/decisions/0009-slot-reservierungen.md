# 0009 – Slot-Reservierungen und Konfliktauflösung

- **Status:** angenommen
- **Datum:** 2026-12-14
- **Phase:** 1 (M1, Aufgabe 1.9, Issue #12)
- **Ergänzt durch:** 0046 (Schlüssel ist ein Slot oder ein Gegenstand; beim
  Aufheben gilt die Reservierung bis zum Ende der Interaktion), 0021
  (Reservierung je Schritt), 0024 (Warteschlangen), 0027 (Haushaltsaufgaben
  werden vor den Slots vergeben), 0050 (Spieler: wer in der Schlange untätig ist, verliert den Platz)

## Kontext

Bis #11 belegte ein Agent einen Slot erst beim Start der Interaktion. Wählten
zwei Agenten denselben Slot, merkte der spätere das erst bei Ankunft und brach
mit „Slot belegt“ ab. Der Projektplan („Reservierung und Warteschlangen“)
verlangt eine Reservierung vor dem Losgehen. Sie soll ein Zeitlimit haben und
automatisch verfallen. Konflikte im selben Tick sollen deterministisch
aufgelöst werden: früheste geschätzte Ankunft zuerst, bei Gleichstand die
kleinste `AgentId`.

## Entscheidung

- **Schlüssel ist der Slot:** `SlotKey { object, slot }`, nicht die
  Interaktion, weil mehrere Interaktionen denselben Slot nutzen können.
  `Reservations` ist eine Ressource im Zustand und geht in den Hash. Sie hält je
  Agent höchstens eine Reservierung (Ein-Schritt-Tasks in M1).
- **Invariante:** Eine Reservierung besteht genau so lange, wie ihr Inhaber
  einen reisenden `CurrentTask` zu diesem Slot hat.
  - Sie entsteht in `begin_task` vor der ersten Kante.
  - Beim Start der Interaktion geht sie in die Belegung
    (`ObjectState::occupied_slots`) über.
  - Jedes Taskende läuft über `drop_task` und gibt sie frei: Abbruch,
    Abschluss, gescheiterter Beginn, Leerlauf, verlorener Konflikt.
  - `SimWorld::despawn_agent` gibt Reservierung und Belegung frei. Es ist wie
    `spawn_agent` öffentlich, für den Besitzer der Simulation (Spiel, später
    Bewohner-Generierung 1.10); Tools ändern den Zustand weiter nur über
    Intents. Ein so beendeter Task erzeugt kein `TaskEvent`.
- **Zeitlimit:** Verfall bei geschätzter Ankunft plus
  `RESERVATION_TOLERANCE` (5 Spielminuten).
  - Ein Umweg verschiebt Ankunft und Verfall (`renew`).
  - Verfällt die Reservierung trotzdem, bricht der Reisende mit
    „Reservierung verfallen“ ab (`expire_reservations` zu Beginn von
    `advance_tasks` in `SimSet::Execute`, früher `advance_travel`).
  - Der Verfallszeitpunkt ist ein Ereignis für den Ereignissprung, damit Lauf
    mit und ohne Sprung identisch bleiben.
- **Vertrag:** Ein von einem anderen reservierter Slot gilt als nicht
  verfügbar (`InteractionError::SlotReserved`). Das gilt in der Bewertung, beim
  Start im aktuellen Raum und für den Spieler.
- **Auflösung:** `decide_actions` läuft in vier Phasen.
  1. Bewerten (nur lesend).
  2. Wählen nach `AgentId`; der Zufallswurf je Agent bleibt unverändert.
  3. Je Slot gewinnt das kleinste Paar (geschätzte Ankunft, `AgentId`).
     Starts im aktuellen Raum haben die Ankunft „jetzt“ und nehmen
     gleichberechtigt teil.
  4. Anwenden nach `AgentId`.
- **Verlierer** wählen im Folgetick neu (`DecisionOutcome::SlotTaken`). Dann ist
  der Slot reserviert oder belegt und fällt aus der Bewertung. Es gibt also
  keinen Abbruch bei Ankunft mehr, nur weil ein anderer schneller war.

## Alternativen

- **Neuwahl im selben Tick in mehreren Runden:** Das spart einen Tick
  (0,5 Spielsekunden), braucht aber eine iterative Auflösung. Verworfen, weil
  der Gewinn vernachlässigbar ist.
- **Reservierung bis zum Ende der Interaktion:** Belegung und Reservierung
  würden sich doppeln. Verworfen; die Belegung übernimmt ab dem Start.
- **Verfall lazy beim nächsten Zugriff:** Der Zeitpunkt der Freigabe hinge vom
  nächsten Zugriff ab, und der Hash mit und ohne Ereignissprung könnte
  auseinanderlaufen. Verworfen.

## Folgen

- Warteschlangen und „Warten statt neu wählen“ fehlen noch. Verlierer wählen
  immer neu; Warteplätze folgen, wenn Tasks das in Daten erlauben.
- Für NPCs verfällt eine Reservierung in M1 praktisch nie: Die Ankunft ist
  deterministisch, und ein Umweg erneuert die Reservierung. Wichtig wird der
  Verfall mit Spielerreservierungen (30 Echtsekunden Inaktivität, Randfall-Regel
  4) und mit unterbrechbaren Tasks.
- Der Spieler startet weiter direkt im Raum ohne vorherige Reservierung. Wählt
  ein NPC denselben Slot im selben Tick, gewinnt der NPC, weil `Decide` vor
  `Execute` läuft.
- Monitor (#16) kann „Reservierung verfallen“ als Warnung aus `TaskEvents`
  lesen.
