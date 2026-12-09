# 0003 – MVP-Schnitt

- **Status:** vorgeschlagen
- **Datum:** 2026-12-09
- **Phase:** 0

## Kontext

Der Projektplan führt in neun Phasen zu Version 1.0, definiert aber kein MVP.
Die ersten spielbaren Ergebnisse lägen nach Plan erst am Ende von Phase 4;
der Vermieter-Loop erst in Phase 5. Größtes Projektrisiko ist ein Umfang, der
schneller wächst als der Fortschritt.

## Entscheidung

Ein MVP in zwei Stufen nach `docs/umsetzungsplan-mvp.md`:

- **MVP-Mieter** (Meilenstein M4): Überleben als Mieter im Graubox-Mini-Viertel.
- **MVP-Vermieter** (Meilenstein M5): erstes Haus kaufen, eine Wohnung
  reparieren und vermieten.

Geschnitten wird Breite, nicht Verträge: Interaktionsvertrag, Intents,
Determinismus-Regeln und `NavBackend` bleiben wie im Projektplan. Die
Schnitt-Tabelle im Umsetzungsplan ist verbindlich; wo sie schweigt, gilt der
Projektplan.

## Alternativen

- **Projektplan unverändert abarbeiten:** spielbar erst nach Phase 4, mit
  Blender-Pipeline, Animation und Editor vor dem ersten Spieltest.
- **Nur Simulation als MVP (headless + Monitor):** prüft die Simulation, aber
  nicht die Kernfrage, ob der Spieler-Loop trägt.
- **Nur Mieter-Loop als MVP:** kleiner, aber ohne den Schritt zum Eigentum, der
  das Spiel von anderen Lebenssimulationen unterscheidet; bleibt als
  Rückfallebene (MVP wird bei M4 erklärt).

## Folgen

- Graubox statt Blender-Gebäude; Navigation über eine eigene Rasterlösung
  (Entscheidung 0004) statt Backend-Spike.
- Nach dem MVP werden die verschobenen Punkte in die regulären Phasen 3a bis 5
  zurückgeführt; Phase 3b (Figuren, Animation) startet erst nach dem MVP.
