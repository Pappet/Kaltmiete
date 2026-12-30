# 0068 – Lichtschalter und Türen von Hand

- **Status:** vorgeschlagen, zwölf Punkte vorläufig
- **Datum:** 2026-12-30
- **Phase:** 4 (M4, Issue #247, aus Peters erstem Spieltest)
- **Bezug:** 0034 und 0044 (Raumlicht), 0037 (Bewegung in LOD 0), 0041 (Türblätter),
  0043 (Zugangssperren), 0050 (Spieler-Agent), 0051 (Speichern), 0058 (Autopilot)

## Kontext

Bisher brennt die Lampe eines Raums, solange jemand darin ist, und Türen gehen vor
jedem auf. Beides rechnet nur die Ansicht. Für den Spieler wirkt das wie
Bewegungsmelder und Automatiktüren.

**Festgelegt (Peter, 2026-12-30):** Licht in Wohnungen und Räumen schaltet man
klassisch über Lichtschalter, nicht wie mit einem Bewegungsmelder. Türen öffnet und
schließt man per Aktion, außer vielleicht in Geschäften.

Zu klären ist, was davon in die Simulation gehört. Läufe ohne Spieler sollen
bitgleich bleiben, und je Frame darf nichts über alle Räume neu gebaut werden.

## Entscheidung

### In der Simulation steht nur, was der Spieler verstellt hat

Wo ein Bewohner Licht macht und welche Tür er benutzt, folgt schon aus dem Zustand:
Ort, Tätigkeit, Weg und Uhrzeit. Das noch einmal zu speichern, brächte nichts Neues.
Neu ist nur, was von Hand geschieht. Deshalb gilt:

| | Simulation (Hash, Spielstand) | Ansicht |
| --- | --- | --- |
| Licht | `HandLamps`: Räume, deren Lampe der Spieler gestellt hat, an oder aus | Regel für alle anderen Räume, Überblenden, Schalter im Bild |
| Türen | `OpenDoors`: Türen, die der Spieler offen gelassen hat, und von welcher Seite | Schwung der Blätter, Türen vor Bewohnern, Sperrfläche in geschlossenen Türen |

- Ohne Spieler sind beide Listen leer. Sie kosten dann nichts und schreiben nichts in
  den Hash; alle Hashes bleiben.
- Eingaben sind `Intent::SwitchLamp` und `Intent::SetDoor`. Sie nennen Orte mit ihrer
  stabilen ID und den gewünschten Zustand, nicht „umschalten“. Protokoll und Spielstand
  tragen beide.
- Die Simulation prüft, dass der Spieler am Raum oder an der Tür steht, dass der Raum
  einen Schalter hat und dass er durch die Tür darf.
- Ob Licht brennt oder eine Tür offen steht, ändert an der Simulation nichts: weder
  Wege noch Zugang, Klima oder Stimmung.
